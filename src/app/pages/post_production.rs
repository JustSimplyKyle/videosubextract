use super::detection::{self, DetectedTableState, DetectedTableView, TableMode};
use super::text_converter::ConversionConfig;
use crate::app::{Outcome, format_duration};
use cosmic::{
    Apply,
    widget::{self, segmented_button::SingleSelectModel},
};
use iced::{Alignment, Length, Subscription, Task};
use rfd::AsyncFileDialog;
use std::{fmt::Write, path::PathBuf, time::Duration};
use vse_core::config::ExtractionTarget;
use vse_core::extraction::chapter_writer::{ChapterLocations, EmbedWriter};
use vse_core::extraction::chapters::{ChapterOptions, runs_to_chapters};
use vse_core::fl;
use vse_ui::Widget;
use vse_ui::{
    self as cosmic, Composition,
    widget::{AnimatedDropdown, segmented_button::SingleSelectModelBuilder},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PreviewMode {
    Original,
    Converted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ExportFormat {
    Srt,
    Vtt,
    Ass,
    Txt,
    /// FFmpeg's metadata format, for `ffmpeg -i video -i chapters -map_chapters 1`.
    FfMetadata,
}

impl ExportFormat {
    const fn for_target(target: ExtractionTarget) -> &'static [Self] {
        match target {
            ExtractionTarget::Subtitles => &[Self::Srt, Self::Vtt, Self::Ass, Self::Txt],
            // TXT lists `HH:MM:SS title` lines, the format video sites read chapters from.
            ExtractionTarget::Chapters => &[Self::FfMetadata, Self::Txt],
        }
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Ass => "ass",
            Self::Txt => "txt",
            Self::FfMetadata => "ffmetadata",
        }
    }

    fn label(self) -> String {
        match self {
            Self::FfMetadata => "FFMETADATA".into(),
            _ => self.extension().to_uppercase(),
        }
    }

    fn formats(target: ExtractionTarget) -> SingleSelectModel<Self> {
        let (first, rest) = Self::for_target(target)
            .split_first()
            .expect("every target has an export format");
        rest.iter()
            .fold(
                SingleSelectModelBuilder::new().insert(first.label(), *first),
                |model, format| model.insert(format.label(), *format),
            )
            .with_first_as_active()
            .build()
    }
}

/// Borrowed detection tracks and loaded-video metadata used by post-production.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    pub subtitles: &'a detection::Subtitles,
    pub chapters: &'a detection::Chapters,
    pub video_path: Option<&'a PathBuf>,
    pub video_duration: Duration,
}

impl<'a> Sources<'a> {
    fn track(&self, target: ExtractionTarget) -> &'a detection::Model {
        match target {
            ExtractionTarget::Subtitles => self.subtitles,
            ExtractionTarget::Chapters => self.chapters,
        }
    }
}

const OPENCC_MODES: [(&str, &str); 6] = [
    ("s2tw.json", "s2tw — Simplified → Taiwan"),
    ("s2t.json", "s2t — Simplified → Traditional"),
    ("t2s.json", "t2s — Traditional → Simplified"),
    ("tw2s.json", "tw2s — Taiwan → Simplified"),
    ("s2hk.json", "s2hk — Simplified → Hong Kong"),
    ("hk2s.json", "hk2s — Hong Kong → Simplified"),
];

pub struct Model {
    /// Which track the preview and the format/export controls work on.
    tracks: SingleSelectModel<ExtractionTarget>,
    formats: SingleSelectModel<ExportFormat>,
    preview_modes: SingleSelectModel<PreviewMode>,
    /// User-entered filename override; `None` falls back to the loaded video's stem.
    filename: Option<String>,
    opencc_enabled: bool,
    opencc_mode: usize,
    preserve_line_breaks: bool,
    subtitles_table: DetectedTableState,
    chapters_table: DetectedTableState,
}

impl Default for Model {
    fn default() -> Self {
        let tracks = SingleSelectModelBuilder::from_array(
            ExtractionTarget::ALL.map(|target| (target_label(target), target)),
        )
        .with_first_as_active()
        .build();
        let formats = ExportFormat::formats(*tracks.active_data());

        let preview_modes = SingleSelectModelBuilder::new()
            .insert(fl!("original"), PreviewMode::Original)
            .insert(fl!("converted"), PreviewMode::Converted)
            .with_first_as_active()
            .build();

        Self {
            tracks,
            formats,
            preview_modes,
            filename: None,
            opencc_enabled: false,
            opencc_mode: 0,
            preserve_line_breaks: true,
            subtitles_table: DetectedTableState::default(),
            chapters_table: DetectedTableState::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    SelectTrack(widget::segmented_button::Entity),
    SelectFormat(widget::segmented_button::Entity),
    SelectPreviewMode(widget::segmented_button::Entity),
    FilenameChanged(String),
    ToggleOpenCc(bool),
    SelectOpenCcMode(usize),
    TogglePreserveLineBreaks(bool),
    Export,
    EmbedIntoVideo,
    EmbedFinished(Result<Option<PathBuf>, String>),
    Preview(ExtractionTarget, detection::Message),
    ExportSaved(Result<Option<PathBuf>, String>),
}

pub enum Event {
    Toast(String),
    ConversionConfigChanged(ConversionConfig),
}

impl Model {
    fn shown_track(&self) -> ExtractionTarget {
        *self.tracks.active_data()
    }

    const fn table(&self, target: ExtractionTarget) -> &DetectedTableState {
        match target {
            ExtractionTarget::Subtitles => &self.subtitles_table,
            ExtractionTarget::Chapters => &self.chapters_table,
        }
    }

    const fn table_mut(&mut self, target: ExtractionTarget) -> &mut DetectedTableState {
        match target {
            ExtractionTarget::Subtitles => &mut self.subtitles_table,
            ExtractionTarget::Chapters => &mut self.chapters_table,
        }
    }

    fn effective_filename<'a>(&'a self, video_path: Option<&'a PathBuf>) -> &'a str {
        if let Some(filename) = &self.filename {
            return filename;
        }
        video_path
            .and_then(|path| path.file_stem())
            .and_then(|stem| stem.to_str())
            .unwrap_or("subtitles")
    }

    pub(crate) fn conversion_config(&self) -> ConversionConfig {
        ConversionConfig::new(
            self.opencc_enabled
                .then_some(OPENCC_MODES[self.opencc_mode].0),
            self.preserve_line_breaks,
        )
    }

    pub fn refresh_language(&mut self) {
        let tracks = self.tracks.entries().keys().copied().collect::<Vec<_>>();
        for (id, target) in tracks.into_iter().zip(ExtractionTarget::ALL) {
            self.tracks.text_set(id, target_label(target));
        }

        let preview_modes = self
            .preview_modes
            .entries()
            .keys()
            .copied()
            .collect::<Vec<_>>();
        if let Some(id) = preview_modes.first() {
            self.preview_modes.text_set(*id, fl!("original"));
        }
        if let Some(id) = preview_modes.get(1) {
            self.preview_modes.text_set(*id, fl!("converted"));
        }
    }

    fn selected_format(&self) -> ExportFormat {
        *self.formats.active_data()
    }

    fn timestamp(duration: Duration, separator: char) -> String {
        let total_seconds = duration.as_secs();
        format!(
            "{:02}:{:02}:{:02}{separator}{:03}",
            total_seconds / 3_600,
            (total_seconds % 3_600) / 60,
            total_seconds % 60,
            duration.subsec_millis()
        )
    }

    /// Chapters as they will be exported, with any conversion applied to their titles.
    fn chapters(sources: Sources<'_>) -> ChapterLocations {
        let runs = sources
            .chapters
            .results()
            .iter()
            .map(|result| {
                let mut run = result.subtitle.clone();
                run.set_text(result.text_for_display(true).to_owned());
                run
            })
            .collect::<Vec<_>>();
        runs_to_chapters(
            &runs,
            sources.video_duration,
            &ChapterOptions {
                min_length: sources.chapters.chapter_params().min_chapter_length(),
                leading_title: fl!("intro-chapter"),
            },
        )
    }

    fn export_text(&self, sources: Sources<'_>) -> eyre::Result<String> {
        let results = sources.track(self.shown_track()).results();
        Ok(match self.selected_format() {
            ExportFormat::FfMetadata => Self::chapters(sources).into_ffmetadata()?,
            ExportFormat::Txt if self.shown_track().is_chapters() => Self::chapters(sources)
                .0
                .iter()
                .map(|chapter| format!("{} {}", format_duration(chapter.start), chapter.name))
                .collect::<Vec<_>>()
                .join("\n"),
            ExportFormat::Srt => detection::to_srt(results),
            ExportFormat::Vtt => {
                let mut output = String::from("WEBVTT\n\n");
                for result in results.iter() {
                    writeln!(
                        output,
                        "{} --> {}\n{}\n",
                        Self::timestamp(result.subtitle.start_timestamp, '.'),
                        Self::timestamp(result.subtitle.end_timestamp, '.'),
                        result.text_for_display(true)
                    )
                    .ok();
                }
                output
            }
            ExportFormat::Ass => {
                let mut output = String::from(
                    "[Script Info]\nScriptType: v4.00+\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\nStyle: Default,Arial,24,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,10,10,10,1\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
                );
                for result in results.iter() {
                    let start = Self::timestamp(result.subtitle.start_timestamp, '.');
                    let end = Self::timestamp(result.subtitle.end_timestamp, '.');
                    writeln!(
                        output,
                        "Dialogue: 0,{}, {},Default,,0,0,0,,{}",
                        start.trim_start_matches('0'),
                        end.trim_start_matches('0'),
                        result.text_for_display(true).replace('\n', "\\N")
                    )
                    .ok();
                }
                output
            }
            ExportFormat::Txt => results
                .iter()
                .map(|result| result.text_for_display(true))
                .collect::<Vec<_>>()
                .join("\n\n"),
        })
    }

    fn update(&mut self, message: Message, sources: Sources<'_>) -> Outcome<Message, Event> {
        match message {
            Message::SelectTrack(id) => {
                self.tracks.activate(id);
                self.formats = ExportFormat::formats(self.shown_track());
                Outcome::None
            }
            Message::SelectFormat(id) => {
                self.formats.activate(id);
                Outcome::None
            }
            Message::SelectPreviewMode(id) => {
                self.preview_modes.activate(id);
                Outcome::None
            }
            Message::FilenameChanged(filename) => {
                self.filename = Some(filename);
                Outcome::None
            }
            Message::ToggleOpenCc(enabled) => {
                self.opencc_enabled = enabled;
                Outcome::Event(Event::ConversionConfigChanged(self.conversion_config()))
            }
            Message::SelectOpenCcMode(mode) => {
                self.opencc_mode = mode.min(OPENCC_MODES.len() - 1);
                Outcome::Event(Event::ConversionConfigChanged(self.conversion_config()))
            }
            Message::TogglePreserveLineBreaks(preserve) => {
                self.preserve_line_breaks = preserve;
                Outcome::Event(Event::ConversionConfigChanged(self.conversion_config()))
            }
            Message::Preview(target, message) => {
                if let detection::Message::Scrolled {
                    offset,
                    viewport_height,
                    ..
                } = message
                {
                    self.table_mut(target).set_scroll(offset, viewport_height);
                }
                Outcome::None
            }
            Message::Export => {
                let contents = self.export_text(sources)?;
                let extension = self.selected_format().extension();
                let filename = format!(
                    "{}.{}",
                    self.effective_filename(sources.video_path).trim(),
                    extension
                );
                let filter_name = if self.shown_track().is_chapters() {
                    fl!("chapter-file")
                } else {
                    fl!("subtitle-file")
                };
                Outcome::Run(Task::perform(
                    async move {
                        let file = AsyncFileDialog::new()
                            .add_filter(filter_name, &[extension])
                            .set_file_name(&filename)
                            .set_directory("./")
                            .save_file()
                            .await;

                        file.map(|file| {
                            std::fs::write(file.path(), contents)
                                .map(|()| file.path().to_path_buf())
                                .map_err(|error| error.to_string())
                        })
                        .transpose()
                    },
                    Message::ExportSaved,
                ))
            }
            Message::ExportSaved(result) => match result {
                Ok(Some(path)) => Outcome::Event(Event::Toast(fl!(
                    "successfully-saved-subtitles",
                    path = path.display().to_string()
                ))),
                Ok(None) => Outcome::None,
                Err(error) => {
                    Outcome::Error(eyre::eyre!("writing the subtitle file failed: {error}"))
                }
            },
            Message::EmbedIntoVideo => {
                let input = sources.video_path.cloned()?;
                let embed = EmbedWriter {
                    chapters: (!sources.chapters.results().is_empty())
                        .then(|| Self::chapters(sources)),
                    subtitles: (!sources.subtitles.results().is_empty())
                        .then(|| detection::to_srt(sources.subtitles.results())),
                };
                let extension = input
                    .extension()
                    .map_or_else(|| "mkv".into(), |ext| ext.to_string_lossy().into_owned());
                let filename = format!(
                    "{}.embedded.{extension}",
                    self.effective_filename(sources.video_path).trim()
                );
                Outcome::Run(Task::perform(
                    async move {
                        let mut dialog = AsyncFileDialog::new()
                            .add_filter(fl!("video"), &[extension.as_str()])
                            .set_file_name(&filename);
                        if let Some(directory) = input.parent() {
                            dialog = dialog.set_directory(directory);
                        }
                        let Some(file) = dialog.save_file().await else {
                            return Ok(None);
                        };
                        let output = file.path().to_path_buf();
                        // FFmpeg would truncate its own input before reading it.
                        if output == input {
                            return Err(fl!("embed-same-file"));
                        }
                        smol::unblock(move || embed_into_video(&input, output, embed))
                            .await
                            .map(Some)
                    },
                    Message::EmbedFinished,
                ))
            }
            Message::EmbedFinished(result) => match result {
                Ok(Some(path)) => Outcome::Event(Event::Toast(fl!(
                    "embedded-into-video",
                    path = path.display().to_string()
                ))),
                Ok(None) => Outcome::None,
                Err(error) => {
                    Outcome::Error(eyre::eyre!("embedding into the video failed: {error}"))
                }
            },
        }
    }

    /// `shown` is the source model of the track being previewed; the status describes it.
    fn video_summary<'a>(
        sources: Sources<'a>,
        shown: &'a detection::Model,
    ) -> impl Widget<Message> + 'a {
        let filename = sources
            .video_path
            .and_then(|path| path.file_name())
            .map_or_else(
                || fl!("no-video-loaded"),
                |name| name.to_string_lossy().into_owned(),
            );
        let details = format!(
            "{} · {}",
            fl!("subtitle-count", count = sources.subtitles.results().len()),
            fl!("chapter-count", count = sources.chapters.results().len()),
        );
        let chapters = shown.target().is_chapters();
        let (status, state) = match shown.state {
            detection::State::Empty => (
                fl!("not-completed"),
                fl!("subtitle-extraction-not-completed"),
            ),
            detection::State::SearchActive => {
                (fl!("processing"), fl!("subtitle-extraction-in-progress"))
            }
            detection::State::Finished => {
                let state = match (shown.results().is_empty(), chapters) {
                    (true, false) => fl!("no-subtitles-ready"),
                    (true, true) => fl!("no-chapters-ready"),
                    (false, false) => fl!("subtitles-ready-for-export"),
                    (false, true) => fl!("chapters-ready-for-export"),
                };
                (fl!("completed"), state)
            }
        };

        widget::row![
            widget::column![
                widget::text::body(filename)
                    .font(cosmic::font::semibold())
                    .width(Length::Fill)
                    .wrapping(iced::widget::text::Wrapping::None)
                    .ellipsis(iced::widget::text::Ellipsis::End),
                widget::text::caption(details)
            ]
            .width(Length::Fill)
            .spacing(cosmic::theme::spacing().space_xxs),
            widget::column![
                widget::text(status)
                    .style(cosmic::theme::text::accent)
                    .align_x(iced::widget::text::Alignment::Right)
                    .width(Length::Fill),
                widget::text::caption(state)
                    .align_x(iced::widget::text::Alignment::Right)
                    .width(Length::Fill)
            ]
            .width(Length::Fixed(220.0))
            .spacing(cosmic::theme::spacing().space_xxs)
        ]
        .align_y(Alignment::Center)
        .padding(cosmic::theme::spacing().space_m)
        .apply(widget::container)
        .style(cosmic::theme::container::card)
        .width(Length::Fill)
    }

    /// `export_disabled` is about the shown track; embedding uses both tracks.
    fn export_settings<'a>(
        &'a self,
        sources: Sources<'a>,
        export_disabled: bool,
        embed_disabled: bool,
    ) -> impl Widget<Message> + 'a {
        let spacing = cosmic::theme::spacing();
        let track_section = widget::settings::section().title(fl!("track")).add(
            widget::segmented_control::horizontal(&self.tracks)
                .fill()
                .on_activate(Message::SelectTrack),
        );
        let format_tabs =
            widget::segmented_control::horizontal(&self.formats).on_activate(Message::SelectFormat);
        let filename = widget::text_input("subtitles", self.effective_filename(sources.video_path))
            .on_input(Message::FilenameChanged)
            .width(Length::Fixed(220.0))
            .apply(widget::AnimatedTextInput::from);
        let conversion_labels = OPENCC_MODES
            .iter()
            .map(|(_, label)| *label)
            .collect::<Vec<_>>();
        let conversion = widget::dropdown(
            conversion_labels,
            Some(self.opencc_mode),
            Message::SelectOpenCcMode,
        )
        .width(Length::Fixed(260.0))
        .apply(AnimatedDropdown::from);

        let format_section = widget::settings::section()
            .title(fl!("format"))
            .add(format_tabs);
        let file_section = widget::settings::section()
            .title(fl!("export-settings"))
            .add(widget::settings::item(fl!("filename"), filename));
        let conversion_section = widget::settings::section()
            .title(fl!("chinese-conversion"))
            .add(
                widget::settings::togglable(fl!("apply-opencc-conversion"))
                    .description(fl!("conversion-export-note"))
                    .toggler(self.opencc_enabled, Message::ToggleOpenCc),
            )
            .add(widget::settings::item(fl!("conversion-mode"), conversion))
            .add(
                widget::settings::togglable(fl!("preserve-line-breaks"))
                    .toggler(self.preserve_line_breaks, Message::TogglePreserveLineBreaks),
            );

        let export = widget::button(widget::text(format!(
            "{} .{}",
            fl!("export"),
            self.selected_format().extension().to_uppercase()
        )))
        .style(cosmic::theme::button::suggested)
        .on_press_maybe((!export_disabled).then_some(Message::Export))
        .width(Length::Shrink);
        let embed = widget::button(widget::text(fl!("embed-into-video-action")))
            .style(cosmic::theme::button::suggested)
            .on_press_maybe((!embed_disabled).then_some(Message::EmbedIntoVideo))
            .width(Length::Shrink);
        let embed_section = widget::settings::section()
            .title(fl!("embed-into-video"))
            .add(widget::text::caption(fl!(
                "embed-into-video-description",
                subtitles = sources.subtitles.results().len(),
                chapters = sources.chapters.results().len()
            )))
            .add(embed);
        let sections = vec![
            track_section.build().boxed(),
            format_section.build().boxed(),
            file_section.build().boxed(),
            conversion_section.build().boxed(),
            export.boxed(),
            embed_section.build().boxed(),
        ];

        widget::settings::view_column(sections)
            .spacing(spacing.space_m)
            .height(Length::Fill)
            .width(Length::FillPortion(2))
    }

    fn export_view<'a>(&'a self, sources: Sources<'a>) -> impl Widget<Message> + 'a {
        let shown = self.shown_track();
        let show_converted = matches!(self.preview_modes.active_data(), PreviewMode::Converted);
        let preview_toggle = widget::segmented_control::horizontal(&self.preview_modes)
            .on_activate(Message::SelectPreviewMode);
        let shown_source = sources.track(shown);
        let preview = widget::column![
            widget::row![
                widget::text::title3(fl!("export-preview")),
                widget::Space::new().width(Length::Fill),
                preview_toggle
            ]
            .align_y(Alignment::Center),
            widget::text(fl!("showing-cues", count = shown_source.results().len())),
            DetectedTableView {
                state: self.table(shown),
                results: shown_source.results(),
                mode: TableMode::ReadOnly {
                    show_transformed: show_converted,
                },
                timestamp_above_text: true,
                start_only: shown.is_chapters(),
                show_jump_to_end: false,
            }
            .view()
            .map(move |message| Message::Preview(shown, message)),
        ]
        .spacing(cosmic::theme::spacing().space_s)
        .padding(cosmic::theme::spacing().space_m)
        .height(Length::Fill)
        .apply(widget::container)
        .style(cosmic::theme::container::card)
        .width(Length::FillPortion(3));

        let searching =
            sources.subtitles.state.is_search_active() || sources.chapters.state.is_search_active();
        let export_disabled =
            shown_source.state.is_search_active() || shown_source.results().is_empty();
        let embed_disabled = searching
            || sources.video_path.is_none()
            || (sources.subtitles.results().is_empty() && sources.chapters.results().is_empty());

        widget::row![
            self.export_settings(sources, export_disabled, embed_disabled),
            preview
        ]
        .spacing(cosmic::theme::spacing().space_s)
        .height(Length::Fill)
    }

    fn view<'a>(&'a self, sources: Sources<'a>) -> impl Widget<Message> + 'a {
        let spacing = cosmic::theme::spacing();
        let shown = sources.track(self.shown_track());
        let summary = Self::video_summary(sources, shown);
        let content = self.export_view(sources);

        widget::column![summary, content]
            .spacing(spacing.space_s)
            .height(Length::Fill)
    }
}

impl Composition for Model {
    type Message = Message;

    type Event = Outcome<Message, Event>;

    type ViewContext<'a> = Sources<'a>;

    type UpdateContext<'a> = Sources<'a>;

    type SubscriptionContext<'a> = ();

    fn view<'a>(&'a self, context: Self::ViewContext<'a>) -> impl Widget<Self::Message> + 'a {
        Self::view(self, context)
    }

    fn update(&mut self, message: Self::Message, context: Self::UpdateContext<'_>) -> Self::Event {
        Self::update(self, message, context)
    }

    fn subscription(&self, (): Self::SubscriptionContext<'_>) -> Subscription<Self::Message> {
        Subscription::none()
    }
}

fn target_label(target: ExtractionTarget) -> String {
    match target {
        ExtractionTarget::Subtitles => fl!("target-subtitles"),
        ExtractionTarget::Chapters => fl!("chapters"),
    }
}

/// Remux `input` into `output` with what `embed` adds, copying every existing stream.
fn embed_into_video(
    input: &std::path::Path,
    output: PathBuf,
    embed: EmbedWriter,
) -> Result<PathBuf, String> {
    let mut child = embed
        .into_sidecar(input, &output)
        .map_err(|error| error.to_string())?
        .spawn()
        .map_err(|error| fl!("ffmpeg-start-failed", error = error.to_string()))?;
    let errors = child
        .iter()
        .map_err(|error| fl!("ffmpeg-read-failed", error = error.to_string()))?
        .filter_errors()
        .collect::<Vec<_>>();
    let status = child
        .wait()
        .map_err(|error| fl!("ffmpeg-read-failed", error = error.to_string()))?;

    if status.success() {
        Ok(output)
    } else {
        Err(errors.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;
    use vse_core::config::Config;
    use vse_core::extraction::Subtitle;

    fn add_runs(model: &mut detection::Model, runs: &[(u64, u64, &str)]) {
        let config = Config::default();
        for (start, end, text) in runs {
            let _ = model.update(
                detection::Message::EventFound {
                    subtitle: Subtitle::new(
                        Duration::from_secs(*start),
                        Duration::from_secs(*end),
                        (*text).to_owned(),
                    ),
                    replace_previous: false,
                    preview: RgbaImage::new(1, 1),
                },
                &config,
            );
        }
    }

    fn select<T: PartialEq + 'static>(
        model: &SingleSelectModel<T>,
        value: &T,
    ) -> widget::segmented_button::Entity {
        model
            .entries()
            .iter()
            .find_map(|(id, entry)| (entry.data() == value).then_some(*id))
            .unwrap()
    }

    #[test]
    fn subtitle_and_chapter_tracks_are_borrowed_side_by_side() {
        let mut subtitles = detection::Subtitles::default();
        add_runs(&mut subtitles, &[(1, 2, "line")]);
        let mut chapters = detection::Chapters::default();
        add_runs(&mut chapters, &[(0, 60, "Song")]);
        let sources = Sources {
            subtitles: &subtitles,
            chapters: &chapters,
            video_path: None,
            video_duration: Duration::ZERO,
        };
        let mut model = Model::default();

        assert_eq!(model.selected_format(), ExportFormat::Srt);
        assert_eq!(
            model.export_text(sources).unwrap(),
            "1\n00:00:01,000 --> 00:00:02,000\nline\n\n"
        );

        let chapters_track = select(&model.tracks, &ExtractionTarget::Chapters);
        model.update(Message::SelectTrack(chapters_track), sources);
        assert_eq!(model.selected_format(), ExportFormat::FfMetadata);
    }

    #[test]
    fn chapter_results_export_as_chapters() {
        let subtitles = detection::Subtitles::default();
        let mut chapters = detection::Chapters::default();
        add_runs(&mut chapters, &[(2, 170, "One"), (180, 290, "Two")]);
        let sources = Sources {
            subtitles: &subtitles,
            chapters: &chapters,
            video_path: None,
            video_duration: Duration::from_secs(300),
        };
        let mut model = Model::default();
        let chapters_track = select(&model.tracks, &ExtractionTarget::Chapters);
        model.update(Message::SelectTrack(chapters_track), sources);

        assert_eq!(model.selected_format(), ExportFormat::FfMetadata);
        assert_eq!(
            model.export_text(sources).unwrap(),
            ";FFMETADATA1\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=180000\ntitle=One\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=180000\nEND=300000\ntitle=Two\n"
        );

        let txt = select(&model.formats, &ExportFormat::Txt);
        model.update(Message::SelectFormat(txt), sources);
        assert_eq!(
            model.export_text(sources).unwrap(),
            "00:00:00 One\n00:03:00 Two"
        );
    }

    #[test]
    fn toggling_conversion_settings_emits_config_change() {
        let subtitles = detection::Subtitles::default();
        let chapters = detection::Chapters::default();
        let sources = Sources {
            subtitles: &subtitles,
            chapters: &chapters,
            video_path: None,
            video_duration: Duration::ZERO,
        };
        let mut model = Model::default();

        let outcome = model.update(Message::ToggleOpenCc(true), sources);
        assert!(matches!(
            outcome,
            Outcome::Event(Event::ConversionConfigChanged(config))
                if config == ConversionConfig::new(Some("s2t.json"), true)
        ));

        let outcome = model.update(Message::TogglePreserveLineBreaks(false), sources);
        assert!(matches!(
            outcome,
            Outcome::Event(Event::ConversionConfigChanged(config))
                if config == ConversionConfig::new(Some("s2t.json"), false)
        ));
    }

    #[test]
    fn filename_uses_video_stem_until_user_overrides_it() {
        let model = Model::default();
        let path = PathBuf::from("/tmp/episode01.mkv");
        assert_eq!(model.effective_filename(Some(&path)), "episode01");
        assert_eq!(model.effective_filename(None), "subtitles");

        let mut model = model;
        let subtitles = detection::Subtitles::default();
        let chapters = detection::Chapters::default();
        let sources = Sources {
            subtitles: &subtitles,
            chapters: &chapters,
            video_path: Some(&path),
            video_duration: Duration::ZERO,
        };
        model.update(Message::FilenameChanged("custom".into()), sources);
        assert_eq!(model.effective_filename(Some(&path)), "custom");
    }
}
