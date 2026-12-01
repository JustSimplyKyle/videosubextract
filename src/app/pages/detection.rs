//! A text-detection run over one region of the video and its editable results.
//!
//! The app keeps one [`Model`] per [`ExtractionTarget`]: each detected run of
//! text is a [`DetectedText`], a subtitle line or a chapter title depending on the target.
//!
//! # Source data and presentation state
//!
//! `DetectedText::subtitle` holds the source cue, including its text and timing.
//! Editor actions currently copy `Content::text()` back into that cue. Editor
//! content also holds cursor/selection state; it is not an export representation.
//! `DisplayOnly` holds an optional transformed-text cache and reads original
//! text directly from the source cue in its snapshot.
//! Transformations must never overwrite the source cue. A source replacement
//! invalidates the affected snapshot's transformed text.
//!
//! # Change propagation
//!
//! Mutation helpers return a [`ResultsChanged`] describing an already-applied
//! mutation. They do not notify listeners or synchronize another model. In
//! [`Model::update`], forward that value as [`Event::SyncWithPostProduction`].
//! The application handles the event by calling `post_production::Model::sync`
//! with the latest source results. That method updates the export snapshot,
//! selects conversion inputs, and advances the conversion generation so stale
//! asynchronous replies are ignored. Do not call sync from the collection:
//! coordinating the two models is the application's responsibility.
//!
//! A change is an invalidation hint, not a self-contained patch: it contains no
//! cue data and must be paired with the source state it describes. Preserve event
//! order. If batching multiple mutations, use `Full` unless all affected IDs are
//! represented; forwarding only the final targeted change loses earlier changes.
//! Full synchronization on entry to post-production also covers source resets
//! that do not emit an event (currently `start_search`).
//!
//! # Refactoring direction and current limitations
//!
//! Source text lives in `Subtitle`, with editor content and transformed text as
//! presentation caches. Sync borrows the source collection and copies only cue
//! data and preview handles for affected IDs; editor content is never copied.
//! A full rebuild copies every cue. The export snapshot owns its cue data so it
//! can outlive the borrow of the editing model and keep separate conversion state.
//!
//! The current mutation helpers conservatively report changes even for no-op
//! closures. In particular, cursor/selection actions currently copy text and
//! invalidate conversions too. A more specific mutation API could report an
//! optional change only when source text, timing, or membership actually changes.
//! `Full` resets all transformed caches, and every snapshot sync resets scroll
//! state; these are current implementation choices, not requirements of the
//! notification protocol.

use crate::app::Outcome;
use cosmic::widget::text_editor;
use cosmic::{Apply, Element};
use iced::futures::StreamExt;
use iced::widget::operation::Animation;
use image::RgbaImage;
use indexmap::IndexMap;
use videosubextract::config::{
    ChapterParams, ExtractionTarget, ProcessingResolution, SubtitleDetector,
};
use videosubextract::extraction::{self, OcrHandle, Request as ExtractionRequest, Subtitle};
use videosubextract::native_video_sub_finder::NativeSearchParams;
use videosubextract::ocr::OcrModel;
use videosubextract::video_player::CropRect;
use vse_ui::widget::Viewport;
use vse_ui::{self as cosmic, Composition, icon_button};

use crate::app::*;
use std::time::Duration;

const JUMP_TO_END_DELAY: Duration = Duration::from_secs(3);

const RESULT_ROW_HEIGHT: f32 = 160.0;
const RESULT_PREVIEW_WIDTH: f32 = 320.0;
const RESULT_TIMING_WIDTH: f32 = 132.0;
const RESULT_ROW_OVERSCAN: usize = 3;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct DetectedTextId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
/// Invalidation scope for a source mutation that has already happened.
///
/// Consume this through [`Event::SyncWithPostProduction`] during normal model
/// updates. Explicit `Full` values are appropriate when entering post-production
/// or rebuilding its snapshot. Dropping a value does not undo the mutation.
pub enum ResultsChanged {
    /// Rebuild the entire snapshot, including membership and ordering.
    /// Use for deletion, merge, undo, reset, or several changed cues.
    Full,
    /// Replace one existing cue without changing membership or ordering.
    /// Its transformed cache is invalidated; other cues retain theirs.
    Targeted(DetectedTextId),
    /// Add one new cue at the end, preserving existing transformed caches.
    /// The ID must be new to the destination and present in the source.
    Append(DetectedTextId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DetectedTextIndex(usize);

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DetectedTextTableConfig {
    /// Use a compact, one-based cue number instead of the extracted frame preview.
    pub show_id_instead_of_preview: bool,
    /// Put the cue's time range above its text to preserve horizontal space.
    pub timestamp_above_text: bool,
    /// Render subtitle text without editing controls.
    pub read_only: bool,
    /// Show cached transformed text in read-only mode.
    pub show_transformed: bool,
    /// Show only the start time: chapters end where the next one starts.
    pub start_only: bool,
}

#[derive(Debug, Clone)]
pub struct DetectedText {
    id: DetectedTextId,
    pub subtitle: Subtitle,
    pub preview: widget::image::Handle,
    display: DetectedTextDisplay,
}

#[derive(Debug, Clone)]
pub enum DetectedTextDisplay {
    Editor(text_editor::Content),
    DisplayOnly { transformed: Option<String> },
}

impl DetectedText {
    pub fn new_with_editor(
        id: DetectedTextId,
        subtitle: Subtitle,
        preview: widget::image::Handle,
    ) -> Self {
        let editor_content = text_editor::Content::with_text(subtitle.text());

        Self {
            id,
            subtitle,
            preview,
            display: DetectedTextDisplay::Editor(editor_content),
        }
    }

    pub fn new_with_display(
        id: DetectedTextId,
        subtitle: Subtitle,
        preview: widget::image::Handle,
    ) -> Self {
        Self {
            id,
            subtitle,
            preview,
            display: DetectedTextDisplay::DisplayOnly { transformed: None },
        }
    }

    pub(crate) const fn id(&self) -> DetectedTextId {
        self.id
    }

    pub(crate) fn text_for_display(&self, show_transformed: bool) -> &str {
        if show_transformed
            && let DetectedTextDisplay::DisplayOnly {
                transformed: Some(text),
            } = &self.display
        {
            return text;
        }
        self.original_text()
    }

    pub(crate) fn original_text(&self) -> &str {
        self.subtitle.text()
    }

    /// Copy cue data into a read-only result without copying editor state.
    fn readonly_snapshot(&self) -> Self {
        Self::new_with_display(self.id, self.subtitle.clone(), self.preview.clone())
    }

    pub(crate) const fn needs_transformation(&self) -> bool {
        matches!(
            &self.display,
            DetectedTextDisplay::DisplayOnly {
                transformed: None,
                ..
            }
        )
    }

    fn set_transformed_text(&mut self, text: Option<String>) {
        if let DetectedTextDisplay::DisplayOnly { transformed, .. } = &mut self.display {
            *transformed = text;
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DetectedTexts(IndexMap<DetectedTextId, DetectedText>);

impl DetectedTexts {
    /// Copy source cues into a read-only snapshot, preserving IDs and order.
    /// Editor content is deliberately excluded from the copy.
    pub(crate) fn readonly_snapshot(&self) -> Self {
        Self(
            self.iter()
                .map(|result| (result.id, result.readonly_snapshot()))
                .collect(),
        )
    }

    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn iter(&self) -> indexmap::map::Values<'_, DetectedTextId, DetectedText> {
        self.0.values()
    }

    fn get_index(&self, index: usize) -> Option<&DetectedText> {
        self.0.get_index(index).map(|(_, result)| result)
    }

    fn get(&self, id: DetectedTextId) -> Option<&DetectedText> {
        self.0.get(&id)
    }

    fn last(&self) -> Option<&DetectedText> {
        self.0.last().map(|(_, result)| result)
    }

    /// Apply an unrestricted mutation and conservatively invalidate all cues.
    /// The caller must forward the returned change; no notification is sent here.
    fn with_mut<R>(
        &mut self,
        f: impl FnOnce(&mut IndexMap<DetectedTextId, DetectedText>) -> R,
    ) -> (R, ResultsChanged) {
        (f(&mut self.0), ResultsChanged::Full)
    }

    /// Mutate one existing cue and return its invalidation hint, even for a no-op.
    /// Returns `None` for a stale ID. The closure must preserve the cue's ID.
    fn with_mut_entry<R>(
        &mut self,
        id: DetectedTextId,
        f: impl FnOnce(&mut DetectedText) -> R,
    ) -> Option<(R, ResultsChanged)> {
        self.0
            .get_mut(&id)
            .map(|result| (f(result), ResultsChanged::Targeted(id)))
    }

    /// Append a fresh ID and return the change for the caller to forward.
    fn push(&mut self, result: DetectedText) -> ResultsChanged {
        let id = result.id;
        assert!(self.0.insert(id, result).is_none(), "subtitle ID is unique");
        ResultsChanged::Append(id)
    }
}

impl std::ops::Index<usize> for DetectedTexts {
    type Output = DetectedText;

    fn index(&self, index: usize) -> &Self::Output {
        self.get_index(index).expect("subtitle index is in bounds")
    }
}

#[derive(Default)]
pub struct Model {
    pub state: State,
    pub search_gen: usize,
    pub search_path: Option<std::path::PathBuf>,
    pub search_selection: Option<iced::Rectangle>,
    search_ocr: Option<OcrHandle>,
    search_detector: SubtitleDetector,
    native_search_params: NativeSearchParams,
    post_ocr_processing: bool,
    processing_resolution: ProcessingResolution,
    target: ExtractionTarget,
    chapter_params: ChapterParams,
    results: DetectedTexts,
    // pub preview: Option<widget::image::Handle>,
    pub current_timestamp: Duration,
    pub progress_bar: ProgressBar,
    scrollbar_jump_status: ScrollbarJumpStatus,
    next_result_id: u64,
    result_scroll_offset: f32,
    result_viewport_height: f32,
    zoomed_result_id: Option<DetectedTextId>,
    edit_history: Vec<DetectedTextEdit>,
}

#[derive(Default)]
pub enum State {
    #[default]
    Empty,
    SearchActive,
    Finished,
}

impl State {
    /// Returns `true` if the state is [`Empty`].
    ///
    /// [`Empty`]: State::Empty
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Returns `true` if the state is [`SearchActive`].
    ///
    /// [`SearchActive`]: State::SearchActive
    #[must_use]
    pub const fn is_search_active(&self) -> bool {
        matches!(self, Self::SearchActive)
    }

    /// Returns `true` if the state is [`Finished`].
    ///
    /// [`Finished`]: State::Finished
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(self, Self::Finished)
    }
}

#[derive(Debug, Clone)]
enum DetectedTextEdit {
    Delete {
        index: usize,
        result: DetectedText,
    },
    MergeWithPrevious {
        index: usize,
        previous_end_timestamp: Duration,
        result: DetectedText,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ScrollbarJumpStatus {
    #[default]
    NoShow,
    TimeoutRunning,
    DisplayButton,
}

pub struct ProgressBar(indicatif::ProgressBar);

impl std::ops::Deref for ProgressBar {
    type Target = indicatif::ProgressBar;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Default for ProgressBar {
    fn default() -> Self {
        Self(indicatif::ProgressBar::hidden())
    }
}

#[derive(derive_more::Debug, Clone)]
pub enum Message {
    Progress {
        timestamp: Duration,
    },
    EventFound {
        subtitle: Subtitle,
        replace_previous: bool,
        #[debug("{}x{}", preview.width(), preview.height())]
        preview: RgbaImage,
    },
    Delete(DetectedTextId),
    MergeWithPrevious(DetectedTextId),
    UndoEdit,
    Scrolled {
        at_end: bool,
        offset: f32,
        viewport_height: f32,
    },
    JumpToEnd {
        id: iced::widget::Id,
    },
    ShowJumpToEnd,
    SearchDone,
    SearchError(String),
    GoToPostProduction,
    GoToPrepare(ExtractionTarget),
    SubtitleContentEdit {
        id: DetectedTextId,
        action: text_editor::Action,
    },
    ZoomIntoSubtitle {
        id: DetectedTextId,
    },
    CloseSubtitlePreview,
    None,
}

pub enum Event {
    GoToPostProduction,
    GoToPrepare(ExtractionTarget),
    /// Ask the application to synchronize the export preview from `results()`.
    /// The source mutation is already committed; this event carries its scope.
    SyncWithPostProduction(ResultsChanged),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum VirtualRowKey {
    TopSpacer,
    Row { id: DetectedTextId },
    BottomSpacer,
}

/// A virtualized list that only builds the rows near the viewport.
fn detected_text_table(
    scroll_offset: f32,
    viewport_height: f32,
    results: &DetectedTexts,
    config: DetectedTextTableConfig,
) -> impl Widget<Message> + '_ {
    DetectedTextTable {
        scroll_offset,
        viewport_height,
        results,
        config,
    }
    .view()
}

#[derive(Clone, Copy)]
struct DetectedTextTable<'a> {
    scroll_offset: f32,
    viewport_height: f32,
    results: &'a DetectedTexts,
    config: DetectedTextTableConfig,
}

impl<'a> DetectedTextTable<'a> {
    fn row_pitch() -> f32 {
        RESULT_ROW_HEIGHT
    }
    fn visible_result_range(self, result_count: usize) -> std::ops::Range<usize> {
        let first_visible =
            ((self.scroll_offset / Self::row_pitch()).floor() as usize).min(result_count);

        let visible_end = (((self.scroll_offset + self.viewport_height) / Self::row_pitch()).ceil()
            as usize)
            .max(first_visible.saturating_add(1))
            .min(result_count);

        first_visible.saturating_sub(RESULT_ROW_OVERSCAN)
            ..visible_end
                .saturating_add(RESULT_ROW_OVERSCAN)
                .min(result_count)
    }
    fn spacer(amount: usize) -> impl Widget<Message> {
        let height = amount as f32 * Self::row_pitch();

        widget::Space::new().height(Length::Fixed(height))
    }

    fn wrap_row(item: impl Widget<Message> + 'a) -> impl Widget<Message> + 'a {
        widget::column![item, widget::rule::horizontal(1)].height(Length::Fixed(Self::row_pitch()))
    }

    fn active_subtitles(
        self,
        viewport: Viewport,
        active_range: std::ops::Range<usize>,
    ) -> impl Iterator<Item = (VirtualRowKey, Element<'a, Message>)> {
        self.results
            .iter()
            .skip(active_range.start)
            .take(active_range.len())
            .enumerate()
            .map(move |(relative_index, result)| {
                let index = DetectedTextIndex(active_range.start + relative_index);
                (
                    VirtualRowKey::Row { id: result.id },
                    self.subtitle_row(viewport, index, result)
                        .apply(Self::wrap_row)
                        .boxed(),
                )
            })
    }

    fn timestamp(
        result: &DetectedText,
        render_atop: bool,
        start_only: bool,
    ) -> Element<'_, Message> {
        fn precise_timestamp(timestamp: Duration) -> String {
            let total_seconds = timestamp.as_secs();
            let hours = total_seconds / 3_600;
            let minutes = (total_seconds % 3_600) / 60;
            let seconds = total_seconds % 60;
            let milliseconds = timestamp.subsec_millis();

            format!("{hours:02}:{minutes:02}:{seconds:02}.{milliseconds:03}")
        }
        if start_only {
            widget::text::monotext(precise_timestamp(result.subtitle.start_timestamp))
                .apply(widget::container)
                .width(if render_atop {
                    Length::Shrink
                } else {
                    Length::Fixed(RESULT_TIMING_WIDTH)
                })
                .boxed()
        } else if render_atop {
            widget::text::monotext(format!(
                "{} → {}",
                precise_timestamp(result.subtitle.start_timestamp),
                precise_timestamp(result.subtitle.end_timestamp)
            ))
            .boxed()
        } else {
            widget::column![
                widget::text::monotext(precise_timestamp(result.subtitle.start_timestamp)),
                widget::text::caption("↓"),
                widget::text::monotext(precise_timestamp(result.subtitle.end_timestamp)),
            ]
            .align_x(Alignment::Center)
            .width(Length::Fixed(RESULT_TIMING_WIDTH))
            .boxed()
        }
    }
    fn subtitle_row(
        self,
        viewport: Viewport,
        index: DetectedTextIndex,
        result: &'a DetectedText,
    ) -> Element<'a, Message> {
        let spacing = cosmic::theme::spacing();

        let is_small = !viewport.at_least(widget::Breakpoint::Expanded);

        let leading = if self.config.show_id_instead_of_preview || is_small {
            widget::text::title3((index.0 + 1).to_string())
                .apply(widget::container)
                .width(Length::Fixed(24.0))
                .center_y(Length::Fill)
                .style(cosmic::theme::container::card)
                .boxed()
        } else {
            widget::image(result.preview.clone())
                .content_fit(iced::ContentFit::Contain)
                .width(Length::Fixed(RESULT_PREVIEW_WIDTH))
                .height(Length::Fill)
                .apply(widget::mouse_area)
                .on_press(Message::ZoomIntoSubtitle { id: result.id })
                .interaction(iced::mouse::Interaction::Pointer)
                .boxed()
        };

        let subtitle_text = if self.config.read_only {
            widget::text(result.text_for_display(self.config.show_transformed))
                .width(Length::Fill)
                .height(Length::Fill)
                .align_y(iced::alignment::Vertical::Center)
                .apply(widget::scrollable)
                .horizontal()
                .width(Length::Fill)
                .height(Length::Fill)
                .apply(widget::container)
                .style(cosmic::theme::container::secondary)
                .padding([spacing.space_s, spacing.space_m])
                .center_y(Length::Fill)
                .height(Length::Fill)
                .boxed()
        } else {
            let DetectedTextDisplay::Editor(content) = &result.display else {
                return widget::text(result.subtitle.text()).boxed();
            };
            Self::text_editor(result.id, content).boxed()
        };

        let timing_and_text = if self.config.timestamp_above_text {
            widget::column![
                Self::timestamp(result, true, self.config.start_only),
                subtitle_text
            ]
            .spacing(spacing.space_xxs)
            .height(Length::Fill)
            .width(Length::Fill)
            .boxed()
        } else {
            widget::row![
                Self::timestamp(result, false, self.config.start_only),
                subtitle_text
            ]
            .spacing(spacing.space_m)
            .height(Length::Fill)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .boxed()
        };

        widget::row![
            leading,
            timing_and_text,
            (!self.config.read_only).then(|| Self::toolbar(index, result.id)),
        ]
        .spacing(spacing.space_m)
        .padding([spacing.space_s, spacing.space_m])
        .height(Length::Fill)
        .align_y(Alignment::Center)
        .boxed()
    }
    fn toolbar(index: DetectedTextIndex, id: DetectedTextId) -> impl Widget<Message> {
        widget::row![
            (index.0 != 0).then(|| Self::merge_with_previous(id)),
            Self::delete(id),
        ]
        .spacing(cosmic::theme::spacing().space_s)
        .align_y(Alignment::Center)
    }
    fn text_editor(
        id: DetectedTextId,
        content: &'a widget::text_editor::Content,
    ) -> impl Widget<Message> + 'a {
        widget::text_editor(content)
            .on_action(move |action| Message::SubtitleContentEdit { id, action })
            .height(Length::Fill)
            .style(|theme, status| {
                let mut style = widget::text_editor::default(theme, status);
                style.border.width = 2.0;
                style
            })
    }
    fn delete(id: DetectedTextId) -> impl Widget<Message> {
        widget::button(icon_button!("edit-delete-symbolic"))
            .on_press(Message::Delete(id))
            .style(cosmic::theme::button::destructive)
    }
    fn merge_with_previous(id: DetectedTextId) -> impl Widget<Message> {
        widget::button(icon_button!("go-up-symbolic"))
            .on_press(Message::MergeWithPrevious(id))
            .style(cosmic::theme::button::icon)
    }
    fn view(self) -> impl Widget<Message> + 'a {
        // we need a keyed column here because without it, state such as "is text_editor selected" will be lost in scrolling since iced treats every "first row" as the same.
        widget::adaptive(move |viewport| {
            let visible_range = self.visible_result_range(self.results.len());
            let active_subtitles = self.active_subtitles(viewport, visible_range.clone());

            let top_spacer = Self::spacer(visible_range.start).boxed();
            let bottom_spacer =
                Self::spacer(self.results.len().saturating_sub(visible_range.end)).boxed();

            iced::widget::keyed::column::Column::with_capacity(visible_range.len() + 2)
                .push(VirtualRowKey::TopSpacer, top_spacer)
                .extend(active_subtitles)
                .push(VirtualRowKey::BottomSpacer, bottom_spacer)
                .width(Length::Fill)
        })
    }
}

/// The search page: progress, controls, live results, and the zoomed preview.
fn detection_view(model: &Model, video_duration: Duration) -> impl Widget<Message> + '_ {
    DetectionView {
        model,
        video_duration,
    }
    .view()
}

#[derive(Clone, Copy)]
struct DetectionView<'a> {
    model: &'a Model,
    video_duration: Duration,
}

impl<'a> DetectionView<'a> {
    fn format_eta(duration: Duration) -> String {
        let seconds = duration.as_secs();

        if seconds < 60 {
            fl!("eta-seconds", seconds = seconds)
        } else {
            // Round the seconds to the nearest minute.
            let minutes = ((seconds + 30) / 60).max(1);

            fl!("eta-minutes", minutes = minutes)
        }
    }

    fn status(self, viewport: Viewport) -> Element<'a, Message> {
        self.model
            .progress_bar
            .set_length(self.video_duration.as_millis() as u64);

        if matches!(self.model.state, State::Empty) {
            return widget::text(if self.model.target.is_chapters() {
                fl!("no-active-chapter-search")
            } else {
                fl!("no-active-search")
            })
            .style(cosmic::theme::text::accent)
            .boxed();
        }

        if matches!(self.model.state, State::Finished) {
            let count = self.model.results.len();
            return widget::text(if self.model.target.is_chapters() {
                fl!("complete-chapters-found", count = count)
            } else {
                fl!("complete-subtitles-found", count = count)
            })
            .style(cosmic::theme::text::accent)
            .boxed();
        }

        let status_text = if viewport.is_expanded() {
            widget::text(fl!(
                "elapsed-status",
                elapsed = self.model.progress_bar.elapsed().apply(format_duration),
                igt = self.model.current_timestamp.apply(format_duration),
                eta = self.model.progress_bar.eta().apply(Self::format_eta)
            ))
            .style(cosmic::theme::text::accent)
        } else {
            widget::text(self.model.progress_bar.elapsed().apply(format_duration))
                .style(cosmic::theme::text::accent)
        };

        let progress_bar = widget::progress_bar(
            0.0..=1.0,
            self.model.current_timestamp.as_secs_f32() / self.video_duration.as_secs_f32(),
        )
        .length(Length::Fill);

        widget::row!(status_text, progress_bar)
            .spacing(cosmic::theme::spacing().space_s)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .boxed()
    }

    fn controls(self, viewport: Viewport) -> impl Widget<Message> + 'a {
        let button = match self.model.state {
            State::Empty => Some((fl!("page-prepare"), Message::GoToPrepare(self.model.target))),
            State::SearchActive => Some((fl!("post-production"), Message::GoToPostProduction)),
            State::Finished => None,
        }
        .map(|(text, msg)| {
            widget::button(widget::text(text))
                .style(cosmic::theme::button::suggested)
                .on_press(msg)
        });
        let undo_edit = icon_button!("edit-undo-symbolic")
            .style(cosmic::theme::button::icon)
            .on_press_maybe((!self.model.edit_history.is_empty()).then_some(Message::UndoEdit));

        widget::row![self.status(viewport), undo_edit, button]
            .spacing(cosmic::theme::spacing().space_s)
            .align_y(Alignment::Center)
    }

    fn preview_card(title: String, handle: &'a widget::image::Handle) -> impl Widget<Message> + 'a {
        widget::column!(
            widget::text(title),
            widget::image(handle)
                .width(Length::Fill)
                .height(Length::Fixed(120.))
                .content_fit(iced::ContentFit::Contain)
        )
        .align_x(Alignment::Center)
        .apply(widget::container)
        .style(cosmic::theme::container::card)
        .padding(20)
    }

    fn header(self) -> Option<impl Widget<Message> + 'a> {
        self.model
            .results
            .last()
            .map(|x| Self::preview_card(fl!("current"), &x.preview))
    }

    fn scrolled(scroll: iced::widget::scrollable::Scroll) -> Message {
        let viewport = scroll.viewport;
        let content_fits = viewport.content.height <= viewport.bounds.height + 1.0;
        let at_end = content_fits || viewport.relative_offset().y >= 0.999;
        Message::Scrolled {
            at_end,
            offset: viewport.absolute_offset().y,
            viewport_height: viewport.bounds.height,
        }
    }

    fn results(self) -> impl Widget<Message> + 'a {
        let config = DetectedTextTableConfig {
            timestamp_above_text: true,
            start_only: self.model.target.is_chapters(),
            ..Default::default()
        };
        self.model.results_table(config, true)
    }

    fn zoomed_preview(result: &'a DetectedText) -> impl Widget<Message> + 'a {
        cosmic::components::dialog(
            fl!("subtitle-preview"),
            widget::image(result.preview.clone())
                .expand(true)
                .content_fit(iced::ContentFit::Contain),
            icon_button!("window-close-symbolic")
                .style(cosmic::theme::button::icon)
                .on_press(Message::CloseSubtitlePreview),
        )
        .apply(widget::container)
        .center(Length::Fill)
        .style(|_| widget::container::background(iced::Color::from_rgba(0., 0., 0., 0.45)))
    }
    fn view(self) -> impl Widget<Message> + 'a {
        widget::adaptive(move |viewport| {
            let content = widget::column![self.header(), self.controls(viewport), self.results()]
                .spacing(cosmic::theme::spacing().space_s);

            let zoomed_result = self
                .model
                .zoomed_result_id
                .and_then(|id| self.model.results.get(id));

            widget::stack![content, zoomed_result.map(Self::zoomed_preview)]
        })
    }
}

impl Model {
    /// A model that only ever holds results for `target`; the app keeps one per target.
    pub(crate) fn new(target: ExtractionTarget) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    pub(crate) fn results(&self) -> &DetectedTexts {
        &self.results
    }

    pub(crate) const fn target(&self) -> ExtractionTarget {
        self.target
    }

    pub(crate) const fn chapter_params(&self) -> ChapterParams {
        self.chapter_params
    }

    fn result_index(&self, id: DetectedTextId) -> Option<DetectedTextIndex> {
        self.results.0.get_index_of(&id).map(DetectedTextIndex)
    }

    pub(crate) fn results_table(
        &self,
        config: DetectedTextTableConfig,
        show_jump_to_end: bool,
    ) -> impl Widget<Message> + '_ {
        let scrollable_id = iced::widget::Id::new("scrollable");
        let jump_to_end = (show_jump_to_end
            && self.scrollbar_jump_status == ScrollbarJumpStatus::DisplayButton)
            .then_some(
                widget::button(widget::text(fl!("jump-to-latest")))
                    .style(cosmic::theme::button::suggested)
                    .on_press(Message::JumpToEnd {
                        id: scrollable_id.clone(),
                    })
                    .apply(iced::widget::bottom_right)
                    .padding(cosmic::theme::spacing().space_m),
            );

        let results = detected_text_table(
            self.result_scroll_offset,
            self.result_viewport_height,
            &self.results,
            config,
        )
        .apply(widget::container)
        .height(Length::Fill)
        .apply(widget::scrollable)
        .on_scroll(DetectionView::scrolled)
        .id(scrollable_id);

        iced::widget::stack![results, jump_to_end]
            .apply(widget::container)
            .style(cosmic::theme::container::list)
            .height(Length::Fill)
    }
    pub fn start_search(
        &mut self,
        path: std::path::PathBuf,
        selection: Option<iced::Rectangle>,
        config: &Config,
    ) {
        self.state = State::SearchActive;
        self.search_gen += 1;
        self.search_path = Some(path);
        self.search_selection = selection;
        self.search_ocr = Some(OcrHandle::new(config.ocr_model.clone()));
        self.search_detector = config.subtitle_detector;
        self.native_search_params = config.native_search_params;
        self.post_ocr_processing = config.post_ocr_processing;
        self.processing_resolution = config.processing_resolution;
        self.chapter_params = config.chapter_params;
        let _ = self.results.with_mut(IndexMap::clear);
        self.current_timestamp = Duration::ZERO;
        self.edit_history.clear();
        self.progress_bar.reset();
        self.scrollbar_jump_status = ScrollbarJumpStatus::NoShow;
        self.zoomed_result_id = None;
        self.next_result_id = 0;
        self.result_scroll_offset = 0.0;
        self.result_viewport_height = 0.0;
    }

    fn update(&mut self, message: Message, config: &Config) -> Outcome<Message, Event> {
        self.set_ocr_model(config.ocr_model.clone());
        match message {
            Message::Progress { timestamp } => {
                self.progress_bar.set_position(timestamp.as_millis() as u64);
                self.current_timestamp = timestamp;
                Outcome::None
            }
            Message::EventFound {
                subtitle,
                replace_previous,
                preview,
            } => {
                let preview = widget::image::Handle::from_rgba(
                    preview.width(),
                    preview.height(),
                    preview.into_raw(),
                );
                if replace_previous && let Some(previous_id) = self.results.last().map(|x| x.id) {
                    let (_, changed) = self.results.with_mut(|results| {
                        let previous = results.last_mut().unwrap().1;
                        *previous = DetectedText::new_with_editor(previous_id, subtitle, preview);
                    });
                    return Outcome::Event(Event::SyncWithPostProduction(changed));
                }
                let id = DetectedTextId(self.next_result_id);
                self.next_result_id = self.next_result_id.wrapping_add(1);
                let changed = self
                    .results
                    .push(DetectedText::new_with_editor(id, subtitle, preview));
                Outcome::Event(Event::SyncWithPostProduction(changed))
            }
            Message::SearchDone => {
                self.state = State::Finished;
                Outcome::None
            }
            Message::SearchError(e) => {
                self.state = State::Empty;
                Outcome::Error(eyre::eyre!("subtitle search failed: {e}"))
            }
            Message::GoToPostProduction => Outcome::Event(Event::GoToPostProduction),
            Message::GoToPrepare(x) => Outcome::Event(Event::GoToPrepare(x)),
            Message::Scrolled {
                at_end,
                offset,
                viewport_height,
            } => {
                self.result_scroll_offset = offset;
                self.result_viewport_height = viewport_height;
                if at_end {
                    self.scrollbar_jump_status = ScrollbarJumpStatus::NoShow;
                    Outcome::None
                } else if matches!(self.scrollbar_jump_status, ScrollbarJumpStatus::NoShow) {
                    self.scrollbar_jump_status = ScrollbarJumpStatus::TimeoutRunning;

                    Outcome::Run(Task::perform(smol::Timer::after(JUMP_TO_END_DELAY), |_| {
                        Message::ShowJumpToEnd
                    }))
                } else {
                    Outcome::None
                }
            }
            Message::JumpToEnd { id } => {
                self.scrollbar_jump_status = ScrollbarJumpStatus::NoShow;
                Outcome::Run(iced::widget::operation::scrollable::snap_to_end(
                    id,
                    Animation::Smooth,
                ))
            }
            Message::ShowJumpToEnd => {
                if self.scrollbar_jump_status == ScrollbarJumpStatus::TimeoutRunning {
                    self.scrollbar_jump_status = ScrollbarJumpStatus::DisplayButton;
                }
                Outcome::None
            }
            Message::Delete(id) => {
                if let Some(DetectedTextIndex(index)) = self.result_index(id) {
                    let (result, changed) = self
                        .results
                        .with_mut(|results| results.shift_remove_index(index).unwrap().1);
                    self.edit_history
                        .push(DetectedTextEdit::Delete { index, result });
                    return Outcome::Event(Event::SyncWithPostProduction(changed));
                }
                Outcome::None
            }
            Message::MergeWithPrevious(id) => {
                if let Some(DetectedTextIndex(index)) = self.result_index(id)
                    && index > 0
                {
                    let ((result, previous_end_timestamp), changed) =
                        self.results.with_mut(|results| {
                            let result = results.shift_remove_index(index).unwrap().1;
                            let previous_end_timestamp = std::mem::replace(
                                &mut results
                                    .get_index_mut(index - 1)
                                    .unwrap()
                                    .1
                                    .subtitle
                                    .end_timestamp,
                                result.subtitle.end_timestamp,
                            );
                            (result, previous_end_timestamp)
                        });
                    self.edit_history.push(DetectedTextEdit::MergeWithPrevious {
                        index,
                        previous_end_timestamp,
                        result,
                    });
                    return Outcome::Event(Event::SyncWithPostProduction(changed));
                }
                Outcome::None
            }
            Message::UndoEdit => {
                if let Some(edit) = self.edit_history.pop() {
                    let (_, changed) = self.results.with_mut(|results| match edit {
                        DetectedTextEdit::Delete { index, result } => {
                            let index = index.min(results.len());
                            results.shift_insert(index, result.id, result);
                        }
                        DetectedTextEdit::MergeWithPrevious {
                            index,
                            previous_end_timestamp,
                            result,
                        } => {
                            if let Some(previous) = index
                                .checked_sub(1)
                                .and_then(|index| results.get_index_mut(index))
                                .map(|(_, result)| result)
                            {
                                previous.subtitle.end_timestamp = previous_end_timestamp;
                                let index = index.min(results.len());
                                results.shift_insert(index, result.id, result);
                            }
                        }
                    });
                    return Outcome::Event(Event::SyncWithPostProduction(changed));
                }
                Outcome::None
            }
            Message::SubtitleContentEdit { id, action } => {
                if let Some(((), changed)) = self.results.with_mut_entry(id, |result| {
                    if let DetectedTextDisplay::Editor(content) = &mut result.display {
                        content.perform(action);
                        result.subtitle.set_text(content.text());
                    }
                }) {
                    return Outcome::Event(Event::SyncWithPostProduction(changed));
                }
                Outcome::None
            }
            Message::ZoomIntoSubtitle { id } => {
                self.zoomed_result_id = Some(id);
                Outcome::None
            }
            Message::CloseSubtitlePreview => {
                self.zoomed_result_id = None;
                Outcome::None
            }
            Message::None => Outcome::None,
        }
    }

    pub fn set_ocr_model(&self, ocr: OcrModel) {
        if let Some(search_ocr) = &self.search_ocr {
            search_ocr.set(ocr);
        }
    }

    /// Apply a source snapshot using the supplied invalidation scope.
    ///
    /// `source` is borrowed from the editing model; only affected cues are copied
    /// into read-only results, without cloning editor content.
    /// Unaffected destination entries retain their transformed caches. If a
    /// targeted ID cannot be resolved, this rebuilds from the supplied snapshot
    /// and returns `Full`, so the caller can schedule conversion for every cue.
    /// Append checks that the ID is new and is the last cue in the source, and
    /// that the collection lengths differ by one; otherwise it rebuilds.
    /// This updates local state only; it does not emit another source-change event.
    pub(crate) fn sync_result_from_source(
        &mut self,
        source: &DetectedTexts,
        changed: ResultsChanged,
    ) -> ResultsChanged {
        let applied = match changed {
            ResultsChanged::Full => {
                self.results = source.readonly_snapshot();
                ResultsChanged::Full
            }
            ResultsChanged::Targeted(id) => {
                let source_result = source.get(id);
                let target = self.results.0.get_mut(&id);
                if let (Some(source_result), Some(target)) = (source_result, target) {
                    *target = source_result.readonly_snapshot();
                    ResultsChanged::Targeted(id)
                } else {
                    self.results = source.readonly_snapshot();
                    ResultsChanged::Full
                }
            }
            ResultsChanged::Append(id) => {
                if let Some(source_result) = source.get(id)
                    && !self.results.0.contains_key(&id)
                    && source.len() == self.results.len() + 1
                    && source.last().map(DetectedText::id) == Some(id)
                {
                    self.results.0.insert(id, source_result.readonly_snapshot());
                    ResultsChanged::Append(id)
                } else {
                    self.results = source.readonly_snapshot();
                    ResultsChanged::Full
                }
            }
        };
        self.result_scroll_offset = 0.0;
        self.result_viewport_height = 0.0;
        self.scrollbar_jump_status = ScrollbarJumpStatus::NoShow;
        applied
    }

    pub(crate) fn set_transformed_text(
        &mut self,
        id: DetectedTextId,
        text: Option<String>,
    ) -> bool {
        let Some(result) = self.results.0.get_mut(&id) else {
            return false;
        };
        result.set_transformed_text(text);
        true
    }

    pub(crate) fn clear_transformed_text(&mut self) {
        for result in self.results.0.values_mut() {
            result.set_transformed_text(None);
        }
    }

    fn view(&self, video_duration: Duration) -> impl Widget<Message> + '_ {
        detection_view(self, video_duration)
    }

    /// `active` is whether this model's page is showing; only that page takes shortcuts.
    fn subscription(&self, video_frame_rate: f64, active: bool) -> Subscription<Message> {
        let mut subscriptions = vec![];
        if self.state.is_search_active()
            && let Some(path) = &self.search_path
            && let Some(ocr) = &self.search_ocr
        {
            let search = DetectionSubscription {
                key: DetectionKey {
                    generation: self.search_gen,
                    path: path.clone(),
                },
                selection: self.search_selection,
                frame_rate: video_frame_rate,
                ocr: ocr.clone(),
                detector: self.search_detector,
                native_search_params: self.native_search_params,
                post_ocr_processing: self.post_ocr_processing,
                processing_resolution: self.processing_resolution,
                target: self.target,
                chapter_params: self.chapter_params,
            };
            subscriptions.push(Subscription::run_with(search, detection_stream));
        }

        if active {
            subscriptions.push(iced::keyboard::listen().map(|x| match x {
                iced::keyboard::Event::KeyPressed {
                    key: iced::keyboard::Key::Character(x),
                    modifiers: iced::keyboard::Modifiers::CTRL,
                    repeat,
                    ..
                } if x == "z" && !repeat => Message::UndoEdit,
                _ => Message::None,
            }));
        }
        Subscription::batch(subscriptions)
    }
}

/// Detection page model specialized for subtitles.
pub struct Subtitles(Model);

impl Default for Subtitles {
    fn default() -> Self {
        Self(Model::new(ExtractionTarget::Subtitles))
    }
}

impl std::ops::Deref for Subtitles {
    type Target = Model;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Subtitles {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Composition for Subtitles {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = Duration;
    type UpdateContext<'a> = &'a Config;
    type SubscriptionContext<'a> = (f64, bool);

    fn view<'a>(
        &'a self,
        video_duration: Self::ViewContext<'a>,
    ) -> impl Widget<Self::Message> + 'a {
        self.0.view(video_duration)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        self.0.update(message, config)
    }

    fn subscription(
        &self,
        (video_frame_rate, active): Self::SubscriptionContext<'_>,
    ) -> Subscription<Self::Message> {
        self.0.subscription(video_frame_rate, active)
    }
}

/// Detection page model specialized for chapters.
pub struct Chapters(Model);

impl Default for Chapters {
    fn default() -> Self {
        Self(Model::new(ExtractionTarget::Chapters))
    }
}

impl std::ops::Deref for Chapters {
    type Target = Model;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Chapters {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Composition for Chapters {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = Duration;
    type UpdateContext<'a> = &'a Config;
    type SubscriptionContext<'a> = (f64, bool);

    fn view<'a>(
        &'a self,
        video_duration: Self::ViewContext<'a>,
    ) -> impl Widget<Self::Message> + 'a {
        self.0.view(video_duration)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        self.0.update(message, config)
    }

    fn subscription(
        &self,
        (video_frame_rate, active): Self::SubscriptionContext<'_>,
    ) -> Subscription<Self::Message> {
        self.0.subscription(video_frame_rate, active)
    }
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = Duration;
    type UpdateContext<'a> = &'a Config;
    /// The video frame rate, and whether this model's page is showing.
    type SubscriptionContext<'a> = (f64, bool);

    fn view<'a>(
        &'a self,
        video_duration: Self::ViewContext<'a>,
    ) -> impl Widget<Self::Message> + 'a {
        Self::view(self, video_duration)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        Self::update(self, message, config)
    }

    fn subscription(
        &self,
        (video_frame_rate, active): Self::SubscriptionContext<'_>,
    ) -> Subscription<Self::Message> {
        Self::subscription(self, video_frame_rate, active)
    }
}

pub(crate) fn to_srt(results: &DetectedTexts) -> String {
    extraction::to_srt(
        &results
            .iter()
            .map(|result| {
                let mut subtitle = result.subtitle.clone();
                subtitle.set_text(result.text_for_display(true).to_owned());
                subtitle
            })
            .collect::<Vec<_>>(),
    )
}

#[derive(Clone, Hash, PartialEq, Eq)]
struct DetectionKey {
    generation: usize,
    path: std::path::PathBuf,
}

struct DetectionSubscription {
    key: DetectionKey,
    selection: Option<iced::Rectangle>,
    frame_rate: f64,
    ocr: OcrHandle,
    detector: SubtitleDetector,
    native_search_params: NativeSearchParams,
    post_ocr_processing: bool,
    processing_resolution: ProcessingResolution,
    target: ExtractionTarget,
    chapter_params: ChapterParams,
}

impl std::hash::Hash for DetectionSubscription {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state);
        self.selection
            .map(|selection| {
                (
                    selection.x.to_bits(),
                    selection.y.to_bits(),
                    selection.width.to_bits(),
                    selection.height.to_bits(),
                )
            })
            .hash(state);
        self.frame_rate.to_bits().hash(state);
        self.post_ocr_processing.hash(state);
        self.processing_resolution.hash(state);
        self.target.hash(state);
        self.chapter_params.hash(state);
    }
}

fn detection_stream(
    search: &DetectionSubscription,
) -> impl futures::Stream<Item = Message> + Send + use<> {
    let request = ExtractionRequest {
        input: search.key.path.clone(),
        crop: search.selection.map(|selection| CropRect {
            x: selection.x,
            y: selection.y,
            width: selection.width,
            height: selection.height,
        }),
        ocr: search.ocr.clone(),
        detector: search.detector,
        native_search_params: search.native_search_params,
        // A chapter is defined by its title, so repeats of one always merge.
        post_ocr_processing: search.post_ocr_processing || search.target.is_chapters(),
        merge_gap: (!search.target.is_chapters()).then_some(extraction::SUBTITLE_MERGE_GAP),
        sample_interval: search
            .target
            .is_chapters()
            .then(|| search.chapter_params.sample_interval()),
        processing_resolution: search.processing_resolution,
        progress_interval: 100,
        include_progress_preview: false,
    };

    extraction::stream(request).map(|event| match event {
        extraction::Event::Progress { timestamp, .. } => Message::Progress { timestamp },
        extraction::Event::SubtitleFound {
            subtitle,
            preview,
            replace_previous,
        } => Message::EventFound {
            subtitle,
            preview,
            replace_previous,
        },
        extraction::Event::Finished => Message::SearchDone,
        extraction::Event::Error(error) => Message::SearchError(format!("{error:#?}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detection(start: u64, end: u64, text: &str, replace_previous: bool) -> Message {
        Message::EventFound {
            subtitle: Subtitle::new(
                Duration::from_secs(start),
                Duration::from_secs(end),
                text.to_owned(),
            ),
            replace_previous,
            preview: RgbaImage::new(1, 1),
        }
    }

    #[test]
    fn post_ocr_processing_merges_adjacent_duplicate_text() {
        let mut model = Model::default();
        let config = Config::default();

        model.update(detection(0, 1, "same text", false), &config);
        model.update(detection(0, 3, "same text", true), &config);

        assert_eq!(model.results.len(), 1);
        assert_eq!(
            model.results[0].subtitle.end_timestamp,
            Duration::from_secs(3)
        );
    }

    #[test]
    fn post_ocr_processing_can_be_disabled() {
        let mut model = Model::default();
        let config = Config {
            post_ocr_processing: false,
            ..Config::default()
        };

        model.update(detection(0, 1, "same text", false), &config);
        model.update(detection(2, 3, "same text", false), &config);

        assert_eq!(model.results.len(), 2);
    }

    fn model_with_three_results() -> (Model, Config, [DetectedTextId; 3]) {
        let mut model = Model::default();
        let config = Config::default();

        model.update(detection(0, 1, "first", false), &config);
        model.update(detection(2, 3, "second", false), &config);
        model.update(detection(4, 5, "third", false), &config);

        let ids = [
            model.results[0].id,
            model.results[1].id,
            model.results[2].id,
        ];
        (model, config, ids)
    }

    #[test]
    fn deletion_resolves_stable_id_after_indices_shift() {
        let (mut model, config, [first_id, second_id, third_id]) = model_with_three_results();

        model.update(Message::Delete(first_id), &config);
        model.update(Message::Delete(third_id), &config);

        assert_eq!(model.results.len(), 1);
        assert_eq!(model.results[0].id, second_id);
        assert_eq!(model.results[0].subtitle.text(), "second");
    }

    #[test]
    fn edit_targets_stable_id_after_indices_shift() {
        let (mut model, config, [first_id, second_id, third_id]) = model_with_three_results();

        model.update(Message::Delete(first_id), &config);
        model.update(
            Message::SubtitleContentEdit {
                id: second_id,
                action: text_editor::Action::Edit(text_editor::Edit::Insert('!')),
            },
            &config,
        );

        let second = model
            .results
            .iter()
            .find(|result| result.id == second_id)
            .expect("the edited subtitle remains present");
        let third = model
            .results
            .iter()
            .find(|result| result.id == third_id)
            .expect("the other subtitle remains present");
        assert!(second.subtitle.text().contains('!'));
        assert_eq!(third.subtitle.text(), "third");
    }

    #[test]
    fn stale_edit_event_does_not_edit_replacement_at_same_index() {
        let (mut model, config, [_first_id, second_id, third_id]) = model_with_three_results();

        model.update(Message::Delete(second_id), &config);
        model.update(
            Message::SubtitleContentEdit {
                id: second_id,
                action: text_editor::Action::Edit(text_editor::Edit::Insert('!')),
            },
            &config,
        );

        let third = model
            .results
            .iter()
            .find(|result| result.id == third_id)
            .expect("the following subtitle remains present");
        assert_eq!(third.subtitle.text(), "third");
        assert!(!model.results.iter().any(|result| result.id == second_id));
    }

    #[test]
    fn merge_resolves_stable_id_after_indices_shift() {
        let (mut model, config, [first_id, second_id, third_id]) = model_with_three_results();

        model.update(Message::Delete(first_id), &config);
        model.update(Message::MergeWithPrevious(third_id), &config);

        assert_eq!(model.results.len(), 1);
        assert_eq!(model.results[0].id, second_id);
        assert_eq!(
            model.results[0].subtitle.end_timestamp,
            Duration::from_secs(5)
        );
    }

    #[test]
    fn undo_merge_restores_stable_identity_and_order() {
        let (mut model, config, [first_id, second_id, third_id]) = model_with_three_results();

        model.update(Message::MergeWithPrevious(third_id), &config);
        model.update(Message::UndoEdit, &config);

        assert_eq!(
            model
                .results
                .iter()
                .map(|result| result.id)
                .collect::<Vec<_>>(),
            vec![first_id, second_id, third_id]
        );
        assert_eq!(
            model.results[1].subtitle.end_timestamp,
            Duration::from_secs(3)
        );
    }
}
