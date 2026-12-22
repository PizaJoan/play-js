//! What survives a restart.

use std::time::Duration;

use eframe::egui::ThemePreference;
use rust_runjs::compile::Language;
use rust_runjs::run::Options;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub auto_run: bool,
    pub auto_log: bool,
    pub show_undefined: bool,
    pub align_results: bool,
    pub time_limit_seconds: u32,
    pub font_size: f32,
    pub theme: ThemePreference,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_run: true,
            auto_log: true,
            show_undefined: false,
            align_results: true,
            time_limit_seconds: 5,
            font_size: 14.0,
            theme: ThemePreference::System,
        }
    }
}

impl Settings {
    pub const FONT_SIZES: std::ops::RangeInclusive<f32> = 9.0..=32.0;
    pub const TIME_LIMITS: std::ops::RangeInclusive<u32> = 1..=600;

    pub fn run_options(&self, language: Language) -> Options {
        Options {
            language,
            auto_log: self.auto_log,
            show_undefined: self.show_undefined,
            time_limit: Duration::from_secs(self.time_limit_seconds.into()),
        }
    }

    pub fn change_font_size(&mut self, by: f32) {
        let (smallest, largest) = Self::FONT_SIZES.into_inner();
        self.font_size = (self.font_size + by).clamp(smallest, largest);
    }

    pub fn reset_font_size(&mut self) {
        self.font_size = Self::default().font_size;
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub text: String,
    pub language: Language,
    pub origin: SavedOrigin,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedOrigin {
    Scratch(u32),
    /// A path that is not valid Unicode cannot be written to the state file, so it is a `String`.
    File {
        path: String,
        modified: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
    /// Share of the width that the editor gets.
    pub split: f32,
    pub settings: Settings,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            split: 0.5,
            settings: Settings::default(),
        }
    }
}
