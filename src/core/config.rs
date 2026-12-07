// SPDX-License-Identifier: MPL-2.0

use cosmic_config::{self, CosmicConfigEntry, cosmic_config_derive::CosmicConfigEntry};
use serde::{Deserialize, Serialize};

use crate::fl;
use crate::native_video_sub_finder::NativeSearchParams;
use crate::ocr::{self, OcrModel};

#[derive(Debug, Default, Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
pub enum Language {
    #[default]
    English,
    ZhTw,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::ZhTw];

    pub fn labels() -> Vec<String> {
        vec![fl!("language-english"), fl!("language-zh-tw")]
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::ZhTw => "zh-TW",
        }
    }
}

/// Which palette the interface uses.
#[derive(Debug, Default, Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum Appearance {
    /// Follow the system's light or dark preference.
    #[default]
    System,
    Dark,
    Light,
}

impl Appearance {
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    pub fn labels() -> Vec<String> {
        vec![
            fl!("appearance-system"),
            fl!("appearance-dark"),
            fl!("appearance-light"),
        ]
    }
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum ProcessingResolution {
    Hd720,
    #[default]
    FullHd1080,
    UltraHd4k,
    None,
}

impl ProcessingResolution {
    pub const ALL: [Self; 4] = [Self::Hd720, Self::FullHd1080, Self::UltraHd4k, Self::None];
    pub fn labels() -> Vec<String> {
        vec![
            fl!("resolution-720p"),
            fl!("resolution-1080p"),
            fl!("resolution-4k"),
            fl!("resolution-none"),
        ]
    }

    pub const fn max_height(self) -> Option<u32> {
        match self {
            Self::Hd720 => Some(720),
            Self::FullHd1080 => Some(1080),
            Self::UltraHd4k => Some(2160),
            Self::None => None,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
pub enum SubtitleDetector {
    #[default]
    OriginalCpp,
    RustRewrite,
}

impl SubtitleDetector {
    pub const ALL: [Self; 2] = [Self::OriginalCpp, Self::RustRewrite];
    pub fn labels() -> Vec<String> {
        vec![fl!("original-cpp"), fl!("rust-rewrite-wip")]
    }
}

/// What the region selected on Prepare contains.
#[derive(Debug, Default, Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub enum ExtractionTarget {
    /// Subtitles: every text change is a cue.
    #[default]
    Subtitles,
    /// A title card: every text change starts a chapter.
    Chapters,
}

impl ExtractionTarget {
    pub const ALL: [Self; 2] = [Self::Subtitles, Self::Chapters];
    pub fn labels() -> Vec<String> {
        vec![fl!("target-subtitles"), fl!("target-chapters")]
    }

    pub const fn is_chapters(self) -> bool {
        matches!(self, Self::Chapters)
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct ChapterParams {
    /// Frames per second handed to the detector; title cards change rarely,
    /// so checking every frame only costs time.
    pub sample_fps: u32,
    /// Chapters shorter than this are absorbed into the previous one.
    pub min_chapter_secs: u32,
}

impl Default for ChapterParams {
    fn default() -> Self {
        Self {
            sample_fps: 2,
            min_chapter_secs: 10,
        }
    }
}

impl ChapterParams {
    pub fn sample_interval(self) -> std::time::Duration {
        std::time::Duration::from_secs(1) / self.sample_fps.max(1)
    }

    pub const fn min_chapter_length(self) -> std::time::Duration {
        std::time::Duration::from_secs(self.min_chapter_secs as u64)
    }
}

#[derive(Debug, Clone, CosmicConfigEntry, PartialEq)]
#[version = 7]
pub struct Config {
    pub language: Language,
    pub appearance: Appearance,
    pub ocr_model: OcrModel,
    pub custom_ocrs: Vec<ocr::plugin_loader::DynamicLibrary>,
    pub subtitle_detector: SubtitleDetector,
    pub native_search_params: NativeSearchParams,
    pub post_ocr_processing: bool,
    pub processing_resolution: ProcessingResolution,
    pub extraction_target: ExtractionTarget,
    pub chapter_params: ChapterParams,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Language::default(),
            appearance: Appearance::default(),
            ocr_model: OcrModel::default(),
            custom_ocrs: Vec::new(),
            subtitle_detector: SubtitleDetector::default(),
            native_search_params: NativeSearchParams::default(),
            post_ocr_processing: true,
            processing_resolution: ProcessingResolution::default(),
            extraction_target: ExtractionTarget::default(),
            chapter_params: ChapterParams::default(),
        }
    }
}
