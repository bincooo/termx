//! Small status indicators. The application owns their visibility and meaning.
use crate::to_hsla;
use gpui::prelude::Refineable;
use gpui::{
    AnyElement, App, Hsla, ParentElement, SharedString, StyleRefinement, Styled, Window, div, px,
    relative,
};
use term_theme::{ColorRgba, UiTokens};

/// Maximum viewport width for workspace tabs, leaving room for status actions.
#[must_use]
pub fn status_workspace_width_limit(content_width: f32) -> f32 {
    if content_width.is_finite() {
        (content_width * 0.32).clamp(0.0, 400.0)
    } else {
        0.0
    }
}

/// Compact, square-cornered shortcut-prefix badge for the status bar.
#[derive(gpui::IntoElement)]
pub struct StatusShortcutBadge {
    label: SharedString,
    bg: Hsla,
    ink: Hsla,
    style: StyleRefinement,
}

impl StatusShortcutBadge {
    pub fn new(label: impl Into<SharedString>, ui: &UiTokens) -> Self {
        let colors = crate::MetroDesignColors::from_ui(ui);
        Self {
            label: label.into(),
            bg: to_hsla(colors.shortcut_bg),
            ink: to_hsla(colors.shortcut_text),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for StatusShortcutBadge {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for StatusShortcutBadge {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .h(px(18.0))
            .px(px(5.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(self.bg)
            .text_color(self.ink)
            .text_size(crate::ui_text_size(11.0))
            .font_weight(gpui::FontWeight::BOLD)
            .whitespace_nowrap()
            .child(self.label.clone());
        el.style().refine(&self.style);
        el
    }
}

/// Horizontal percentage meter used by compact status panels.
#[derive(gpui::IntoElement)]
pub struct Meter {
    percent: f32,
    fill: Hsla,
    track: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl Meter {
    pub fn new(percent: f32, color: ColorRgba, ui: &UiTokens) -> Self {
        Self {
            percent,
            fill: to_hsla(color),
            track: to_hsla(ui.mon_track),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for Meter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Meter {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for Meter {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .w_full()
            .h(px(7.0))
            .flex_shrink_0()
            .bg(self.track)
            .child(
                div()
                    .h_full()
                    .w(relative((self.percent / 100.0).clamp(0.0, 1.0)))
                    .bg(self.fill),
            );
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};
    fn luminance(color: term_theme::ColorRgba) -> f64 {
        let channel = |c: u8| {
            let v = f64::from(c) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    #[test]
    fn workspace_strip_limit_is_bounded_for_narrow_and_large_windows() {
        assert_eq!(status_workspace_width_limit(0.0), 0.0);
        assert_eq!(status_workspace_width_limit(-1.0), 0.0);
        assert_eq!(status_workspace_width_limit(800.0), 256.0);
        assert_eq!(status_workspace_width_limit(2000.0), 400.0);
        assert_eq!(status_workspace_width_limit(f32::NAN), 0.0);
    }

    #[test]
    fn shortcut_badge_colors_are_legible_in_all_themes() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let a = luminance(ui.status_prefix_bg);
            let b = luminance(ui.status_prefix_ink);
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{mode:?}");
        }
    }

    #[test]
    fn monochrome_themes_use_neutral_shortcut_badge_colors() {
        for mode in [MetroThemeMode::Dark, MetroThemeMode::Light] {
            let ui = MetroTheme::for_mode(mode).ui;
            for c in [ui.status_prefix_bg, ui.status_prefix_ink] {
                assert_eq!((c.r, c.g), (c.g, c.b), "{mode:?}");
            }
        }
        let gold = MetroTheme::for_mode(MetroThemeMode::Gold).ui;
        assert_eq!(gold.status_prefix_bg.to_rgb_u32(), 0xd9b45a);
    }

    #[test]
    fn shortcut_badge_is_square_and_compact_in_all_themes() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let badge = StatusShortcutBadge::new("Ctrl+B", &ui);
            assert_eq!(badge.bg, to_hsla(ui.status_prefix_bg));
            assert!(badge.style.corner_radii.top_left.is_none());
            assert_ne!(ui.status_prefix_bg, ui.status_prefix_ink);
        }
    }

    #[test]
    fn meter_accepts_out_of_range_percent() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        for percent in [-10.0, 0.0, 50.0, 100.0, 150.0] {
            let _: Meter = Meter::new(percent, ui.mon_cpu, &ui);
        }
    }
}
