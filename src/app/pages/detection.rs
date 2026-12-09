//! A text-detection run over one region of the video and its editable results.
//!
//! The app keeps one [`Model`] per [`ExtractionTarget`]: each detected run of
//! text is a [`DetectedText`], a subtitle line or a chapter title depending on
//! the target.
//!
//! # Single source of truth and background text conversion
//!
//! Each [`DetectedText`] owns its source [`Subtitle`] (text and timing), frame
//! preview, editable [`text_editor::Content`], and cached transformed text
//! inside [`DetectedTextDisplay`]. Post-production borrows these models directly
//! rather than synchronizing a duplicate snapshot.
//!
//! Whenever a cue is inserted, replaced, edited, or restored via undo, the
//! detection model dispatches a transformation request to the shared background
//! [`ConversionHandle`] thread. Stale replies are dropped by checking each
//! cue's `text_generation`.

use super::text_converter::{ConversionConfig, ConversionHandle, ConversionInput};
use crate::app::Outcome;
use cosmic::widget::text_editor;
use cosmic::{Apply, Element};
use iced::Alignment;
use iced::futures::StreamExt;
use iced::widget::operation::Animation;
use image::RgbaImage;
use indexmap::IndexMap;
use vse_core::config::{ChapterParams, ExtractionTarget, ProcessingResolution, SubtitleDetector};
use vse_core::extraction::{self, OcrHandle, Request as ExtractionRequest, Subtitle};
use vse_core::native_video_sub_finder::NativeSearchParams;
use vse_core::ocr::OcrModel;
use vse_core::video_player::CropRect;
use vse_ui::widget::{AnimatedTextEditor, Viewport};
use vse_ui::{self as cosmic, Composition, icon_button};

use crate::app::*;
use std::cell::OnceCell;
use std::time::Duration;

const JUMP_TO_END_DELAY: Duration = Duration::from_secs(3);

const RESULT_ROW_HEIGHT: f32 = 160.0;
const RESULT_PREVIEW_WIDTH: f32 = 320.0;
const RESULT_TIMING_WIDTH: f32 = 132.0;
const RESULT_ROW_OVERSCAN: usize = 3;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub struct DetectedTextId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DetectedTextIndex(usize);

#[derive(Debug, Clone, Copy)]
pub enum TableMode {
    /// Editable rows with image previews, toolbars, and text editors.
    Editable,
    /// Read-only rows with cue numbers instead of previews, showing original or transformed text.
    ReadOnly { show_transformed: bool },
}

pub struct DetectedTableState {
    scrollable_id: iced::widget::Id,
    scroll_offset: f32,
    viewport_height: f32,
    scrollbar_jump_status: ScrollbarJumpStatus,
}

impl Default for DetectedTableState {
    fn default() -> Self {
        Self {
            scrollable_id: iced::widget::Id::unique(),
            scroll_offset: 0.0,
            viewport_height: 0.0,
            scrollbar_jump_status: ScrollbarJumpStatus::NoShow,
        }
    }
}

impl DetectedTableState {
    pub const fn reset(&mut self) {
        self.scroll_offset = 0.0;
        self.viewport_height = 0.0;
        self.scrollbar_jump_status = ScrollbarJumpStatus::NoShow;
    }

    pub const fn set_scroll(&mut self, offset: f32, viewport_height: f32) {
        self.scroll_offset = offset;
        self.viewport_height = viewport_height;
    }

    fn handle_scroll(
        &mut self,
        at_end: bool,
        offset: f32,
        viewport_height: f32,
    ) -> Outcome<Message, Event> {
        self.set_scroll(offset, viewport_height);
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

    fn jump_to_end(&mut self) -> Outcome<Message, Event> {
        self.scrollbar_jump_status = ScrollbarJumpStatus::NoShow;
        Outcome::Run(iced::widget::operation::scrollable::snap_to_end(
            self.scrollable_id.clone(),
            Animation::Smooth,
        ))
    }

    fn show_jump_to_end(&mut self) {
        if self.scrollbar_jump_status == ScrollbarJumpStatus::TimeoutRunning {
            self.scrollbar_jump_status = ScrollbarJumpStatus::DisplayButton;
        }
    }
}

#[derive(Debug, Clone)]
pub struct DetectedText {
    id: DetectedTextId,
    text_generation: u64,
    pub subtitle: Subtitle,
    pub preview: widget::image::Handle,
    display: DetectedTextDisplay,
}

#[derive(Debug, Clone)]
pub struct DetectedTextDisplay {
    pub editor: text_editor::Content,
    pub transformed: Option<String>,
}

impl DetectedText {
    pub fn new(id: DetectedTextId, subtitle: Subtitle, preview: widget::image::Handle) -> Self {
        let editor = text_editor::Content::with_text(subtitle.text());
        Self {
            id,
            text_generation: 0,
            subtitle,
            preview,
            display: DetectedTextDisplay {
                editor,
                transformed: None,
            },
        }
    }

    pub(crate) const fn id(&self) -> DetectedTextId {
        self.id
    }

    pub(crate) fn text_for_display(&self, show_transformed: bool) -> &str {
        if show_transformed && let Some(text) = &self.display.transformed {
            return text;
        }
        self.original_text()
    }

    pub(crate) fn original_text(&self) -> &str {
        self.subtitle.text()
    }

    fn invalidate_transformation(&mut self) {
        self.display.transformed = None;
        self.text_generation = self.text_generation.wrapping_add(1);
    }

    fn set_text(&mut self, text: String) {
        self.subtitle.set_text(text);
        self.invalidate_transformation();
    }

    fn set_transformed_text(&mut self, text: Option<String>) {
        self.display.transformed = text;
    }

    fn conversion_input(&self) -> ConversionInput {
        ConversionInput {
            id: self.id,
            text_generation: self.text_generation,
            text: self.original_text().to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DetectedTexts(IndexMap<DetectedTextId, DetectedText>);

impl DetectedTexts {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn iter(&self) -> indexmap::map::Values<'_, DetectedTextId, DetectedText> {
        self.0.values()
    }

    fn get(&self, id: DetectedTextId) -> Option<&DetectedText> {
        self.0.get(&id)
    }

    fn get_mut(&mut self, id: DetectedTextId) -> Option<&mut DetectedText> {
        self.0.get_mut(&id)
    }

    fn last(&self) -> Option<&DetectedText> {
        self.0.last().map(|(_, result)| result)
    }

    fn push(&mut self, result: DetectedText) {
        assert!(
            self.0.insert(result.id, result).is_none(),
            "subtitle ID is unique"
        );
    }
}

impl std::ops::Index<usize> for DetectedTexts {
    type Output = DetectedText;

    fn index(&self, index: usize) -> &Self::Output {
        self.0
            .get_index(index)
            .map(|(_, result)| result)
            .expect("subtitle index is in bounds")
    }
}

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
    pub current_timestamp: Duration,
    pub progress_bar: ProgressBar,
    table: DetectedTableState,
    next_result_id: u64,
    zoomed_result_id: Option<DetectedTextId>,
    edit_history: Vec<DetectedTextEdit>,
    converter: ConversionHandle,
    conversion_config: ConversionConfig,
    reconvert_task: Option<iced::task::Handle>,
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
    Transformed {
        id: DetectedTextId,
        text_generation: u64,
        text: Option<String>,
    },
    Delete(DetectedTextId),
    MergeWithPrevious(DetectedTextId),
    UndoEdit,
    Scrolled {
        at_end: bool,
        offset: f32,
        viewport_height: f32,
    },
    JumpToEnd,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum VirtualRowKey {
    TopSpacer,
    Row { id: DetectedTextId },
    BottomSpacer,
}

/// A virtualized list view over [`DetectedTexts`] backed by [`DetectedTableState`].
#[derive(Clone, Copy)]
pub(crate) struct DetectedTableView<'a> {
    pub state: &'a DetectedTableState,
    pub results: &'a DetectedTexts,
    pub mode: TableMode,
    pub timestamp_above_text: bool,
    pub start_only: bool,
    pub show_jump_to_end: bool,
}

impl<'a> DetectedTableView<'a> {
    fn row_pitch() -> f32 {
        RESULT_ROW_HEIGHT
    }

    fn visible_result_range(self, result_count: usize) -> std::ops::Range<usize> {
        let first_visible =
            ((self.state.scroll_offset / Self::row_pitch()).floor() as usize).min(result_count);

        let visible_end = (((self.state.scroll_offset + self.state.viewport_height)
            / Self::row_pitch())
        .ceil() as usize)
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

        let (leading, subtitle_text, toolbar) = match self.mode {
            TableMode::ReadOnly { show_transformed } => {
                let leading = widget::text::title3((index.0 + 1).to_string())
                    .apply(widget::container)
                    .width(Length::Fixed(24.0))
                    .center_y(Length::Fill)
                    .style(cosmic::theme::container::card)
                    .boxed();
                let text = widget::text(result.text_for_display(show_transformed))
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
                    .boxed();
                (leading, text, None)
            }
            TableMode::Editable => {
                let leading = if is_small {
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
                let editor = Self::text_editor(result.id, &result.display.editor).boxed();
                (leading, editor, Some(Self::toolbar(index, result.id)))
            }
        };

        let timing_and_text = if self.timestamp_above_text {
            widget::column![
                Self::timestamp(result, true, self.start_only),
                subtitle_text
            ]
            .spacing(spacing.space_xxs)
            .height(Length::Fill)
            .width(Length::Fill)
            .boxed()
        } else {
            widget::row![
                Self::timestamp(result, false, self.start_only),
                subtitle_text
            ]
            .spacing(spacing.space_m)
            .height(Length::Fill)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .boxed()
        };

        widget::row![leading, timing_and_text, toolbar]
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
            .apply(AnimatedTextEditor::from)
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

    pub(crate) fn view(self) -> impl Widget<Message> + 'a {
        let jump_to_end = (self.show_jump_to_end
            && self.state.scrollbar_jump_status == ScrollbarJumpStatus::DisplayButton)
            .then_some(
                widget::button(widget::text(fl!("jump-to-latest")))
                    .style(cosmic::theme::button::suggested)
                    .on_press(Message::JumpToEnd)
                    .apply(iced::widget::bottom_right)
                    .padding(cosmic::theme::spacing().space_m),
            );

        // We need a keyed column here so state such as which text_editor is focused
        // survives scrolling instead of being attached to positional indices.
        let rows = widget::adaptive(move |viewport| {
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
        .apply(widget::container)
        .height(Length::Fill)
        .apply(widget::scrollable)
        .on_scroll(Self::scrolled)
        .id(self.state.scrollable_id.clone());

        iced::widget::stack![rows, jump_to_end]
            .apply(widget::container)
            .style(cosmic::theme::container::list)
            .height(Length::Fill)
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

        let progress_bar = widget::smooth_progress_bar(
            0.0..=1.0,
            self.model.current_timestamp.as_secs_f32() / self.video_duration.as_secs_f32(),
        )
        .length(Length::Fill)
        .build();

        widget::row!(status_text, progress_bar)
            .spacing(cosmic::theme::spacing().space_s)
            .align_y(Alignment::Center)
            .width(Length::Fill)
            .boxed()
    }

    fn controls(self, viewport: Viewport) -> impl Widget<Message> + 'a {
        let button = match self.model.state {
            State::Empty => Some((fl!("page-prepare"), Message::GoToPrepare(self.model.target))),
            State::SearchActive => None,
            State::Finished => Some((fl!("post-production"), Message::GoToPostProduction)),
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

    fn results(self) -> impl Widget<Message> + 'a {
        DetectedTableView {
            state: &self.model.table,
            results: &self.model.results,
            mode: TableMode::Editable,
            timestamp_above_text: true,
            start_only: self.model.target.is_chapters(),
            show_jump_to_end: true,
        }
        .view()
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
    pub(crate) fn new(target: ExtractionTarget, converter: ConversionHandle) -> Self {
        Self {
            target,
            converter,
            state: Default::default(),
            search_gen: Default::default(),
            search_path: Default::default(),
            search_selection: Default::default(),
            search_ocr: Default::default(),
            search_detector: Default::default(),
            native_search_params: Default::default(),
            post_ocr_processing: Default::default(),
            processing_resolution: Default::default(),
            chapter_params: Default::default(),
            results: Default::default(),
            current_timestamp: Default::default(),
            progress_bar: Default::default(),
            table: Default::default(),
            next_result_id: Default::default(),
            zoomed_result_id: Default::default(),
            edit_history: Default::default(),
            conversion_config: Default::default(),
            reconvert_task: Default::default(),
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

    fn transform_cue(&self, id: DetectedTextId) -> Outcome<Message, Event> {
        if !self.conversion_config.is_active() {
            return Outcome::None;
        }
        let Some(result) = self.results.get(id) else {
            return Outcome::None;
        };
        let converter = self.converter.clone();
        let config = self.conversion_config;
        let input = result.conversion_input();
        Outcome::Run(
            Task::future(async move { converter.convert_one(config, input).await }).then(
                |output| {
                    output.map_or_else(Task::none, |output| {
                        Task::done(Message::Transformed {
                            id: output.id,
                            text_generation: output.text_generation,
                            text: output.text,
                        })
                    })
                },
            ),
        )
    }

    /// Apply a new post-production conversion configuration to all existing cues.
    pub(crate) fn set_conversion_config(&mut self, config: ConversionConfig) -> Task<Message> {
        self.conversion_config = config;
        if let Some(previous) = self.reconvert_task.take() {
            previous.abort();
        }
        for result in self.results.0.values_mut() {
            result.invalidate_transformation();
        }
        if !config.is_active() || self.results.is_empty() {
            return Task::none();
        }
        let items = self
            .results
            .iter()
            .map(DetectedText::conversion_input)
            .collect();
        let (task, handle) = Task::stream(self.converter.convert_stream(config, items))
            .map(|output| Message::Transformed {
                id: output.id,
                text_generation: output.text_generation,
                text: output.text,
            })
            .abortable();
        self.reconvert_task = Some(handle);
        task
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
        if let Some(previous) = self.reconvert_task.take() {
            previous.abort();
        }
        self.results.0.clear();
        self.current_timestamp = Duration::ZERO;
        self.edit_history.clear();
        self.progress_bar.reset();
        self.table.reset();
        self.zoomed_result_id = None;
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
                    let previous = self.results.0.last_mut().unwrap().1;
                    let next_generation = previous.text_generation.wrapping_add(1);
                    let mut replacement = DetectedText::new(previous_id, subtitle, preview);
                    replacement.text_generation = next_generation;
                    *previous = replacement;
                    return self.transform_cue(previous_id);
                }
                let id = DetectedTextId(self.next_result_id);
                self.next_result_id = self.next_result_id.wrapping_add(1);
                self.results.push(DetectedText::new(id, subtitle, preview));
                self.transform_cue(id)
            }
            Message::Transformed {
                id,
                text_generation,
                text,
            } => {
                if let Some(result) = self.results.get_mut(id)
                    && result.text_generation == text_generation
                {
                    result.set_transformed_text(text);
                }
                Outcome::None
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
            } => self.table.handle_scroll(at_end, offset, viewport_height),
            Message::JumpToEnd => self.table.jump_to_end(),
            Message::ShowJumpToEnd => {
                self.table.show_jump_to_end();
                Outcome::None
            }
            Message::Delete(id) => {
                if let Some(DetectedTextIndex(index)) = self.result_index(id) {
                    let result = self.results.0.shift_remove_index(index).unwrap().1;
                    self.edit_history
                        .push(DetectedTextEdit::Delete { index, result });
                }
                Outcome::None
            }
            Message::MergeWithPrevious(id) => {
                if let Some(DetectedTextIndex(index)) = self.result_index(id)
                    && index > 0
                {
                    let result = self.results.0.shift_remove_index(index).unwrap().1;
                    let previous_end_timestamp = std::mem::replace(
                        &mut self
                            .results
                            .0
                            .get_index_mut(index - 1)
                            .unwrap()
                            .1
                            .subtitle
                            .end_timestamp,
                        result.subtitle.end_timestamp,
                    );
                    self.edit_history.push(DetectedTextEdit::MergeWithPrevious {
                        index,
                        previous_end_timestamp,
                        result,
                    });
                }
                Outcome::None
            }
            Message::UndoEdit => {
                let Some(edit) = self.edit_history.pop() else {
                    return Outcome::None;
                };
                let restored_id = match edit {
                    DetectedTextEdit::Delete { index, mut result } => {
                        let id = result.id;
                        result.invalidate_transformation();
                        let index = index.min(self.results.len());
                        self.results.0.shift_insert(index, id, result);
                        Some(id)
                    }
                    DetectedTextEdit::MergeWithPrevious {
                        index,
                        previous_end_timestamp,
                        mut result,
                    } => {
                        if let Some(previous) = index
                            .checked_sub(1)
                            .and_then(|index| self.results.0.get_index_mut(index))
                            .map(|(_, result)| result)
                        {
                            let id = result.id;
                            previous.subtitle.end_timestamp = previous_end_timestamp;
                            result.invalidate_transformation();
                            let index = index.min(self.results.len());
                            self.results.0.shift_insert(index, id, result);
                            Some(id)
                        } else {
                            None
                        }
                    }
                };
                restored_id.map_or(Outcome::None, |id| self.transform_cue(id))
            }
            Message::SubtitleContentEdit { id, action } => {
                let is_edit = action.is_edit();
                if let Some(result) = self.results.get_mut(id) {
                    result.display.editor.perform(action);
                    if is_edit {
                        let text = result.display.editor.text();
                        result.set_text(text);
                        return self.transform_cue(id);
                    }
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

    fn view(&self, video_duration: Duration) -> impl Widget<Message> + '_ {
        detection_view(self, video_duration)
    }

    /// `active` is whether this model's page is showing; only that page takes shortcuts.
    fn subscription(&self, active: bool) -> Subscription<Message> {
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

impl Subtitles {
    pub(crate) fn new(converter: ConversionHandle) -> Self {
        Self(Model::new(ExtractionTarget::Subtitles, converter))
    }
}

impl Default for Subtitles {
    fn default() -> Self {
        Self::new(ConversionHandle::spawn())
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
    type SubscriptionContext<'a> = bool;

    fn view<'a>(
        &'a self,
        video_duration: Self::ViewContext<'a>,
    ) -> impl Widget<Self::Message> + 'a {
        self.0.view(video_duration)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        self.0.update(message, config)
    }

    fn subscription(&self, active: Self::SubscriptionContext<'_>) -> Subscription<Self::Message> {
        self.0.subscription(active)
    }
}

/// Detection page model specialized for chapters.
pub struct Chapters(Model);

impl Chapters {
    pub(crate) fn new(converter: ConversionHandle) -> Self {
        Self(Model::new(ExtractionTarget::Chapters, converter))
    }
}

impl Default for Chapters {
    fn default() -> Self {
        Self::new(ConversionHandle::spawn())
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
    type SubscriptionContext<'a> = bool;

    fn view<'a>(
        &'a self,
        video_duration: Self::ViewContext<'a>,
    ) -> impl Widget<Self::Message> + 'a {
        self.0.view(video_duration)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        self.0.update(message, config)
    }

    fn subscription(&self, active: Self::SubscriptionContext<'_>) -> Subscription<Self::Message> {
        self.0.subscription(active)
    }
}

impl Composition for Model {
    type Message = Message;
    type Event = Outcome<Message, Event>;
    type ViewContext<'a> = Duration;
    type UpdateContext<'a> = &'a Config;
    /// The video frame rate, and whether this model's page is showing.
    type SubscriptionContext<'a> = bool;

    fn view<'a>(
        &'a self,
        video_duration: Self::ViewContext<'a>,
    ) -> impl Widget<Self::Message> + 'a {
        Self::view(self, video_duration)
    }

    fn update(&mut self, message: Self::Message, config: Self::UpdateContext<'_>) -> Self::Event {
        Self::update(self, message, config)
    }

    fn subscription(&self, active: Self::SubscriptionContext<'_>) -> Subscription<Self::Message> {
        Self::subscription(self, active)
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
        let mut model = Model::new(ExtractionTarget::Subtitles, ConversionHandle::spawn());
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
        let mut model = Model::new(ExtractionTarget::Subtitles, ConversionHandle::spawn());
        let config = Config {
            post_ocr_processing: false,
            ..Config::default()
        };

        model.update(detection(0, 1, "same text", false), &config);
        model.update(detection(2, 3, "same text", false), &config);

        assert_eq!(model.results.len(), 2);
    }

    fn model_with_three_results() -> (Model, Config, [DetectedTextId; 3]) {
        let mut model = Model::new(ExtractionTarget::Subtitles, ConversionHandle::spawn());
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

    #[test]
    fn insert_and_edit_dispatch_conversion_when_active_but_cursor_move_does_not() {
        let mut model = Model::new(ExtractionTarget::Subtitles, ConversionHandle::spawn());
        let config = Config::default();

        // Inactive config dispatches no task on insert.
        let outcome = model.update(detection(0, 1, "汉字", false), &config);
        assert!(matches!(outcome, Outcome::None));

        // Activate OpenCC; inserting a new cue dispatches a conversion task.
        let _ = model.set_conversion_config(ConversionConfig::new(Some("s2t.json"), true));
        let outcome = model.update(detection(2, 3, "简体", false), &config);
        assert!(matches!(outcome, Outcome::Run(_)));

        let id = model.results[1].id;
        let text_generation = model.results[1].text_generation;

        // Applying a matching Transformed message populates transformed text.
        model.update(
            Message::Transformed {
                id,
                text_generation,
                text: Some("簡體".to_owned()),
            },
            &config,
        );
        assert_eq!(model.results[1].text_for_display(true), "簡體");

        // Cursor movement must not clear transformed text or dispatch reconversion.
        let outcome = model.update(
            Message::SubtitleContentEdit {
                id,
                action: text_editor::Action::Move(text_editor::Motion::Right),
            },
            &config,
        );
        assert!(matches!(outcome, Outcome::None));
        assert_eq!(model.results[1].text_for_display(true), "簡體");

        // An actual text edit clears transformed text, bumps text_generation, and dispatches conversion.
        let outcome = model.update(
            Message::SubtitleContentEdit {
                id,
                action: text_editor::Action::Edit(text_editor::Edit::Insert('!')),
            },
            &config,
        );
        assert!(matches!(outcome, Outcome::Run(_)));
        assert_eq!(model.results[1].text_generation, text_generation + 1);
        assert_eq!(model.results[1].display.transformed, None);

        // A stale text_generation reply is ignored.
        model.update(
            Message::Transformed {
                id,
                text_generation,
                text: Some("stale generation".to_owned()),
            },
            &config,
        );
        assert_eq!(model.results[1].display.transformed, None);
    }

    #[test]
    fn disabling_conversion_clears_transformed_text_and_rejects_stale_replies() {
        let mut model = Model::new(ExtractionTarget::Subtitles, ConversionHandle::spawn());
        let config = Config::default();
        model.update(detection(0, 1, "汉字", false), &config);
        let id = model.results[0].id;
        let _ = model.set_conversion_config(ConversionConfig::new(Some("s2t.json"), true));
        let active_generation = model.results[0].text_generation;
        model.update(
            Message::Transformed {
                id,
                text_generation: active_generation,
                text: Some("漢字".to_owned()),
            },
            &config,
        );
        assert_eq!(model.results[0].text_for_display(true), "漢字");

        let _ = model.set_conversion_config(ConversionConfig::default());
        assert_eq!(model.results[0].display.transformed, None);
        assert_eq!(model.results[0].text_for_display(true), "汉字");

        // Late reply from the previous config is ignored because text_generation bumped.
        model.update(
            Message::Transformed {
                id,
                text_generation: active_generation,
                text: Some("漢字".to_owned()),
            },
            &config,
        );
        assert_eq!(model.results[0].display.transformed, None);
    }
}
