//! What survives a restart.

use std::time::Duration;

use rust_runjs::compile::Language;
use rust_runjs::run::Options;
use serde::{Deserialize, Serialize};

use super::theme;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub auto_run: bool,
    pub auto_log: bool,
    pub show_undefined: bool,
    /// While the results are on the right.
    pub align_results: bool,
    pub time_limit_seconds: u32,
    pub font_size: f32,
    pub theme: Mode,
    /// Names of themes. One that does not exist stands for the default.
    pub light_theme: String,
    pub dark_theme: String,
    /// Name of the code colours in dark mode. Empty for those of the theme.
    pub dark_syntax: String,
    /// Empty for the font that comes with the app.
    pub code_font: String,
    pub spacing: Spacing,
    pub corners: Corners,
    pub dock: Dock,
}

/// When to use the light theme and when the dark one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Spacing {
    Compact,
    Normal,
    Roomy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Corners {
    Square,
    Soft,
    Round,
}

/// Where the results are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dock {
    Below,
    Right,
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
            theme: Mode::System,
            light_theme: theme::DEFAULT_LIGHT.to_owned(),
            dark_theme: theme::DEFAULT_DARK.to_owned(),
            dark_syntax: String::new(),
            code_font: String::new(),
            spacing: Spacing::Normal,
            corners: Corners::Soft,
            dock: Dock::Below,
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

    /// Shared by the editor and the results so that a result lines up with its code.
    pub fn line_height(&self) -> f32 {
        let factor = match self.spacing {
            Spacing::Compact => 1.4,
            Spacing::Normal => 1.65,
            Spacing::Roomy => 1.95,
        };
        (self.font_size * factor).round()
    }

    pub fn radius(&self) -> f32 {
        match self.corners {
            Corners::Square => 0.0,
            Corners::Soft => 6.0,
            Corners::Round => 12.0,
        }
    }

    pub fn aligned(&self) -> bool {
        self.dock == Dock::Right && self.align_results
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
    /// Share of the width that the editor gets while the results are on the right.
    pub split: f32,
    /// Share of the height that the editor gets while the results are below.
    pub split_below: f32,
    /// Width and height.
    pub window: (f32, f32),
    pub maximized: bool,
    pub settings: Settings,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            split: 0.5,
            split_below: 0.58,
            window: (1100.0, 700.0),
            maximized: false,
            settings: Settings::default(),
        }
    }
}
