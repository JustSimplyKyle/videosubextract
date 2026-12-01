pub mod chapter_writer;
pub mod chapters;
pub mod srt_parser;

use crate::config::{ProcessingResolution, SubtitleDetector};
use crate::native_video_sub_finder::{
    NativeSearchParams, NativeSubtitleEvent, find_subtitles_with,
};
use crate::ocr::{OcrModel, OcrProvider};
use crate::subfinder::{Params as RustSearchParams, SubtitleSearch};
use crate::video_player::{CropRect, VideoDecoder, VideoFrame, mat_to_rgba};
use eyre::Context;
use futures::{Stream, StreamExt};
use image::{DynamicImage, RgbaImage};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

const OCR_PARALLELISM: usize = 4;
/// Identical subtitles further apart than this are separate lines that happen to repeat.
pub const SUBTITLE_MERGE_GAP: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subtitle {
    pub start_timestamp: Duration,
    pub end_timestamp: Duration,
    text: String,
}
impl Subtitle {
    pub const fn new(start_timestamp: Duration, end_timestamp: Duration, text: String) -> Self {
        Self {
            start_timestamp,
            end_timestamp,
            text,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: String) {
        self.text = text;
    }
}

pub fn to_srt(results: &[Subtitle]) -> String {
    use std::fmt::Write;

    results
        .iter()
        .enumerate()
        .fold(String::new(), |mut out, (i, result)| {
            let start = srt_timestamp(result.start_timestamp);
            let end = srt_timestamp(result.end_timestamp);
            writeln!(
                out,
                "{}\n{} --> {}\n{}\n",
                i + 1,
                start,
                end,
                result.text.trim()
            )
            .ok();
            out
        })
}

fn srt_timestamp(timestamp: Duration) -> String {
    let total_ms = timestamp.as_millis();
    let ms = total_ms % 1000;
    let seconds = (total_ms / 1000) % 60;
    let minutes = (total_ms / 60_000) % 60;
    let hours = total_ms / 3_600_000;
    format!("{hours:02}:{minutes:02}:{seconds:02},{ms:03}")
}

#[derive(Clone)]
pub struct OcrHandle(Arc<RwLock<OcrModel>>);

impl OcrHandle {
    pub fn new(model: OcrModel) -> Self {
        Self(Arc::new(RwLock::new(model)))
    }

    fn read(&self) -> OcrModel {
        self.0
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn set(&self, model: OcrModel) {
        *self.0.write().unwrap_or_else(|error| error.into_inner()) = model;
    }
}

#[derive(Clone)]
pub struct Request {
    pub input: PathBuf,
    pub crop: Option<CropRect>,
    pub ocr: OcrHandle,
    pub detector: SubtitleDetector,
    pub native_search_params: NativeSearchParams,
    pub post_ocr_processing: bool,
    /// How far apart identical detections may be and still merge.
    /// `None` merges regardless of the gap between them.
    pub merge_gap: Option<Duration>,
    /// Only hand the detector one frame per interval; `None` keeps every frame.
    pub sample_interval: Option<Duration>,
    pub processing_resolution: ProcessingResolution,
    pub progress_interval: usize,
    pub include_progress_preview: bool,
}

#[derive(Debug)]
pub enum Event {
    Progress {
        timestamp: Duration,
        preview: Option<RgbaImage>,
    },
    SubtitleFound {
        subtitle: Subtitle,
        preview: RgbaImage,
        replace_previous: bool,
    },
    Finished,
    Error(eyre::Report),
}

pub fn stream(request: Request) -> impl Stream<Item = Event> + Send {
    let (progress_tx, progress_rx) = async_channel::bounded::<Event>(OCR_PARALLELISM);
    let (subtitle_tx, subtitle_rx) = async_channel::bounded::<NativeSubtitleEvent>(OCR_PARALLELISM);

    let ocr = request.ocr.clone();
    let post_ocr_processing = request.post_ocr_processing;
    let merge_gap = request.merge_gap;

    let detector_task = smol::unblock(move || run_detector(request, progress_tx, subtitle_tx));

    let subtitle_events = subtitle_rx
        .map(move |event| {
            let ocr = ocr.clone();
            smol::unblock(move || recognize_subtitle(event, &ocr))
        })
        .buffered(OCR_PARALLELISM)
        .scan(None, move |previous, result| {
            let event = match result {
                Ok((mut subtitle, preview)) if !subtitle.text.trim().is_empty() => {
                    let replace_previous = previous.as_ref().is_some_and(|previous| {
                        should_replace_previous(previous, &subtitle, post_ocr_processing, merge_gap)
                    });
                    if replace_previous && let Some(previous) = previous.as_ref() {
                        subtitle.start_timestamp = previous.start_timestamp;
                    }
                    *previous = Some(subtitle.clone());
                    Some(Event::SubtitleFound {
                        subtitle,
                        preview,
                        replace_previous,
                    })
                }
                Ok(_) => None,
                Err(error) => Some(Event::Error(error)),
            };
            futures::future::ready(Some(event))
        })
        .filter_map(futures::future::ready);

    let completion = futures::stream::once(async move {
        match detector_task.await {
            Ok(()) => Event::Finished,
            Err(error) => Event::Error(error.wrap_err("subtitle detector stopped unexpectedly")),
        }
    });

    let progress_closer = progress_rx.clone();
    let results = subtitle_events.chain(completion).boxed();

    futures::stream::select(progress_rx, results).scan(false, move |finished, event| {
        if *finished {
            return futures::future::ready(None);
        }
        if matches!(event, Event::Finished | Event::Error(_)) {
            *finished = true;
            progress_closer.close();
        }
        futures::future::ready(Some(event))
    })
}

fn run_detector(
    request: Request,
    progress_tx: async_channel::Sender<Event>,
    subtitle_tx: async_channel::Sender<NativeSubtitleEvent>,
) -> eyre::Result<()> {
    let input = ffmpeg_the_third::format::input(&request.input)
        .wrap_err("opening the video with FFmpeg")?;
    let iter = VideoDecoder::new(
        input,
        request.crop,
        request.processing_resolution,
        request.sample_interval,
    )
    .wrap_err("initializing the video decoder")?;

    let frame_iter = ProgressIter {
        inner: iter.filter_map(Result::ok),
        progress_tx,
        count: 0,
        interval: request.progress_interval.max(1),
        include_preview: request.include_progress_preview,
    };

    match request.detector {
        SubtitleDetector::OriginalCpp => {
            find_subtitles_with(frame_iter, &request.native_search_params, |event| {
                subtitle_tx
                    .send_blocking(event)
                    .map_err(|_| eyre::eyre!("subtitle OCR receiver closed"))
            })
        }
        SubtitleDetector::RustRewrite => {
            for event in SubtitleSearch::new(frame_iter, RustSearchParams::default()) {
                let event = NativeSubtitleEvent {
                    start_timestamp: event.start_timestamp,
                    end_timestamp: event.end_timestamp,
                    ocr_image: event.sample_bgr,
                };
                subtitle_tx
                    .send_blocking(event)
                    .map_err(|_| eyre::eyre!("subtitle OCR receiver closed"))?;
            }
            Ok(())
        }
    }
}

fn recognize_subtitle(
    event: NativeSubtitleEvent,
    ocr: &OcrHandle,
) -> eyre::Result<(Subtitle, RgbaImage)> {
    let preview = mat_to_rgba(&event.ocr_image)?;
    let image = DynamicImage::ImageRgba8(preview);
    let text = ocr
        .read()
        .recognize_text(&image)
        .wrap_err("recognizing subtitle text")?;
    let preview = image.into_rgba8();

    Ok((
        Subtitle::new(event.start_timestamp, event.end_timestamp, text),
        preview,
    ))
}

fn should_replace_previous(
    previous: &Subtitle,
    current: &Subtitle,
    enabled: bool,
    max_gap: Option<Duration>,
) -> bool {
    let gap = current
        .start_timestamp
        .saturating_sub(previous.end_timestamp);
    enabled
        && max_gap.is_none_or(|max_gap| gap < max_gap)
        && previous.text.trim() == current.text.trim()
}

struct ProgressIter<I> {
    inner: I,
    progress_tx: async_channel::Sender<Event>,
    count: usize,
    interval: usize,
    include_preview: bool,
}

impl<I: Iterator<Item = VideoFrame>> Iterator for ProgressIter<I> {
    type Item = VideoFrame;

    fn next(&mut self) -> Option<Self::Item> {
        let frame = self.inner.next()?;
        self.count += 1;

        if self.count.is_multiple_of(self.interval) {
            let preview = self
                .include_preview
                .then(|| mat_to_rgba(&frame.mat).ok())
                .flatten();
            if self
                .progress_tx
                .send_blocking(Event::Progress {
                    timestamp: frame.timestamp,
                    preview,
                })
                .is_err()
            {
                return None;
            }
        }

        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_srt_timestamps() {
        let subtitles = [Subtitle {
            start_timestamp: Duration::from_millis(1_234),
            end_timestamp: Duration::from_millis(65_678),
            text: " Hello ".into(),
        }];

        assert_eq!(
            to_srt(&subtitles),
            "1\n00:00:01,234 --> 00:01:05,678\nHello\n\n"
        );
    }

    #[test]
    fn adjacent_duplicate_subtitles_are_replaced_when_enabled() {
        let previous = Subtitle {
            start_timestamp: Duration::ZERO,
            end_timestamp: Duration::from_secs(1),
            text: "same text".into(),
        };
        let current = Subtitle {
            start_timestamp: Duration::from_secs(2),
            end_timestamp: Duration::from_secs(3),
            text: " same text ".into(),
        };

        let gap = Some(SUBTITLE_MERGE_GAP);
        assert!(should_replace_previous(&previous, &current, true, gap));
        assert!(!should_replace_previous(&previous, &current, false, gap));
    }

    #[test]
    fn unbounded_merge_gap_merges_distant_duplicates() {
        let previous = Subtitle::new(Duration::ZERO, Duration::from_secs(1), "title".into());
        let current = Subtitle::new(
            Duration::from_secs(60),
            Duration::from_secs(90),
            "title".into(),
        );

        assert!(!should_replace_previous(
            &previous,
            &current,
            true,
            Some(SUBTITLE_MERGE_GAP)
        ));
        assert!(should_replace_previous(&previous, &current, true, None));
    }
}
