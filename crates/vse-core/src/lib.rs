// SPDX-License-Identifier: MPL-2.0

//! Core subtitle and chapter extraction logic, independent of the GUI.

pub use vse_apply::{Apply, ApplyConditional};

pub mod config;
pub mod extraction;
pub mod i18n;
pub mod native_video_sub_finder;
pub mod ocr;
pub mod subfinder;
pub mod video_player;
