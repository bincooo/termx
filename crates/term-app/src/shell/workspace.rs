//! MainView four-zone layout state: panel visibility and widths, theme mode and font size.
//!
//! Enforces TermX's exact 4-zone + full-width StatusBar layout:
//! - Left Panel (`340px` default, full body height: Top `资源管理器 / 会话` + Bottom `文件`)
//! - Center Terminal Panel (flex remaining width & height above Footer Panel)
//! - Right Panel (`280px` default: `监控` / `片段` / `隧道`, collapsible)
//! - Footer Panel (`发送器` — spans Center + Right columns above StatusBar)
//! - StatusBar (`26px`, spans FULL window width at bottom)

use serde::{Deserialize, Serialize};
use term_theme::{Metrics, ThemeMode};

/// A resizable side zone of the four-zone body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneZone {
    Left,
    Right,
    Footer,
}

const fn default_true() -> bool {
    true
}

/// Resizable main view layout parameters persisted across sessions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayoutState {
    pub theme_mode: ThemeMode,
    pub left_panel_visible: bool,
    pub right_panel_visible: bool,
    pub footer_panel_visible: bool,
    #[serde(default = "default_true")]
    pub status_bar_visible: bool,
    pub terminal_fullscreen: bool,
    pub left_width: f32,
    pub right_width: f32,
    pub footer_height: f32,
    #[serde(default)]
    pub footer_upper_collapsed: bool,
    pub font_size_px: f32,
}

impl Default for LayoutState {
    fn default() -> Self {
        let m = Metrics::default();
        Self {
            theme_mode: ThemeMode::Dark,
            left_panel_visible: true,
            right_panel_visible: true,
            footer_panel_visible: true,
            status_bar_visible: true,
            terminal_fullscreen: false,
            left_width: m.left_panel_default_width,
            right_width: m.right_panel_default_width,
            footer_height: m.footer_panel_default_height,
            footer_upper_collapsed: false,
            font_size_px: m.terminal_font_size,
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

    pub fn clamp_sizes(&mut self) {
        let m = Metrics::default();
        self.left_width = self.left_width.clamp(m.panel_min_width, 620.0);
        self.right_width = self.right_width.clamp(m.panel_min_width, 520.0);
        self.footer_height = self.footer_height.clamp(m.footer_panel_min_height, 420.0);
        self.font_size_px = self.font_size_px.round().clamp(10.0, 24.0);
    }

}
