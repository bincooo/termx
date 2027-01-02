//! Serializable workspace layout and main-window state.
//!
//! The model lives here rather than in `term-app` so workspace documents can be
//! loaded and saved without pulling in GPUI or the desktop application.

use serde::{Deserialize, Serialize};
use term_theme::{Metrics, ThemeMode};

/// A resizable side zone of the four-zone body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaneZone {
    Left,
    Right,
    Footer,
}

const fn default_true() -> bool {
    true
}

const fn default_window_width() -> f32 {
    1440.0
}

const fn default_window_height() -> f32 {
    900.0
}

const fn default_footer_split_ratio() -> f32 {
    0.5
}

/// Resizable main view layout parameters persisted in `workspace.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutState {
    pub theme_mode: ThemeMode,
    pub left_panel_visible: bool,
    pub right_panel_visible: bool,
    pub footer_panel_visible: bool,
    #[serde(default)]
    pub left_panel_split: bool,
    #[serde(default)]
    pub right_panel_split: bool,
    #[serde(default)]
    pub footer_panel_split: bool,
    /// Fraction of the left zone's height assigned to its primary pane.
    #[serde(default = "default_footer_split_ratio")]
    pub left_split_ratio: f32,
    /// Fraction of the right zone's height assigned to its primary pane.
    #[serde(default = "default_footer_split_ratio")]
    pub right_split_ratio: f32,
    /// Fraction of the footer width assigned to its left/primary pane.
    #[serde(default = "default_footer_split_ratio")]
    pub footer_split_ratio: f32,
    #[serde(default = "default_true")]
    pub status_bar_visible: bool,
    pub terminal_fullscreen: bool,
    pub left_width: f32,
    pub right_width: f32,
    pub footer_height: f32,
    pub font_size_px: f32,
    /// Optional user terminal color scheme (`.itermcolors` file path);
    /// `None` uses the built-in scheme for the active theme mode.
    #[serde(default)]
    pub terminal_scheme_path: Option<String>,
    /// Whether bold cells render with a bold font weight. Bold never alters
    /// the cell colour (see the terminal engine).
    #[serde(default = "default_true")]
    pub bold_text: bool,
    /// Whether terminal keyword highlighting is enabled (default on).
    #[serde(default = "default_true")]
    pub highlight_keywords: bool,
    /// Main window size in logical pixels, also stored in `workspace.json`.
    #[serde(default = "default_window_width")]
    pub window_width: f32,
    #[serde(default = "default_window_height")]
    pub window_height: f32,
}

/// The workspace document contains the complete layout and window state.
pub type WorkspaceState = LayoutState;

impl Default for LayoutState {
    fn default() -> Self {
        let m = Metrics::default();
        Self {
            theme_mode: ThemeMode::Dark,
            left_panel_visible: true,
            right_panel_visible: true,
            footer_panel_visible: true,
            left_panel_split: false,
            right_panel_split: false,
            footer_panel_split: false,
            left_split_ratio: default_footer_split_ratio(),
            right_split_ratio: default_footer_split_ratio(),
            footer_split_ratio: default_footer_split_ratio(),
            status_bar_visible: true,
            terminal_fullscreen: false,
            left_width: m.left_panel_default_width,
            right_width: m.right_panel_default_width,
            footer_height: m.footer_panel_default_height,
            font_size_px: m.terminal_font_size,
            terminal_scheme_path: None,
            bold_text: true,
            highlight_keywords: true,
            window_width: default_window_width(),
            window_height: default_window_height(),
        }
    }
}

impl LayoutState {
    /// Whether the given side zone is currently shown.
    pub fn panel_visible(&self, zone: PaneZone) -> bool {
        match zone {
            PaneZone::Left => self.left_panel_visible,
            PaneZone::Right => self.right_panel_visible,
            PaneZone::Footer => self.footer_panel_visible,
        }
    }

    /// Show or hide the given side zone.
    pub fn set_panel_visible(&mut self, zone: PaneZone, visible: bool) {
        match zone {
            PaneZone::Left => self.left_panel_visible = visible,
            PaneZone::Right => self.right_panel_visible = visible,
            PaneZone::Footer => self.footer_panel_visible = visible,
        }
    }

    /// Whether the given zone is split into two panes. The footer uses a
    /// left/right split; the other zones use vertically stacked panes.
    pub fn panel_split(&self, zone: PaneZone) -> bool {
        match zone {
            PaneZone::Left => self.left_panel_split,
            PaneZone::Right => self.right_panel_split,
            PaneZone::Footer => self.footer_panel_split,
        }
    }

    pub fn set_panel_split(&mut self, zone: PaneZone, split: bool) {
        match zone {
            PaneZone::Left => self.left_panel_split = split,
            PaneZone::Right => self.right_panel_split = split,
            PaneZone::Footer => self.footer_panel_split = split,
        }
    }

    pub fn split_ratio(&self, zone: PaneZone) -> f32 {
        match zone {
            PaneZone::Left => self.left_split_ratio,
            PaneZone::Right => self.right_split_ratio,
            PaneZone::Footer => self.footer_split_ratio,
        }
    }

    pub fn set_split_ratio(&mut self, zone: PaneZone, ratio: f32) {
        let ratio = ratio.clamp(0.05, 0.95);
        match zone {
            PaneZone::Left => self.left_split_ratio = ratio,
            PaneZone::Right => self.right_split_ratio = ratio,
            PaneZone::Footer => self.footer_split_ratio = ratio,
        }
    }

    pub fn set_footer_split_ratio(&mut self, ratio: f32) {
        self.set_split_ratio(PaneZone::Footer, ratio);
    }

    pub fn window_size(&self) -> (f32, f32) {
        (self.window_width, self.window_height)
    }

    pub fn set_window_size(&mut self, width: f32, height: f32) {
        self.window_width = width;
        self.window_height = height;
    }

    pub fn clamp_sizes(&mut self) {
        let m = Metrics::default();
        self.left_width = self.left_width.clamp(m.panel_min_width, 620.0);
        self.right_width = self.right_width.clamp(m.panel_min_width, 520.0);
        self.footer_height = self.footer_height.clamp(m.footer_panel_min_height, 420.0);
        self.font_size_px = self.font_size_px.round().clamp(10.0, 24.0);
        for zone in [PaneZone::Left, PaneZone::Right, PaneZone::Footer] {
            let ratio = self.split_ratio(zone);
            self.set_split_ratio(zone, ratio);
        }
        self.window_width = self.window_width.max(800.0);
        self.window_height = self.window_height.max(520.0);
    }
}
