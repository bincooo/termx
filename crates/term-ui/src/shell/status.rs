//! Small status indicators. The application owns their visibility and meaning.
use crate::layout::h_stack;
use crate::theme::to_hsla;
use gpui::{ParentElement, SharedString, Styled, div, px, relative};
use term_theme::{ColorRgba};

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
pub fn status_shortcut_badge(label: impl Into<SharedString>, cx: &gpui::App) -> gpui::Div {
    let colors = crate::theme::DesignColors::from_ui(cx);
    h_stack()
        .h(px(18.0))
        .px(px(5.0))
        .flex_shrink_0()
        .justify_center()
        .bg(to_hsla(colors.shortcut_bg))
        .text_color(to_hsla(colors.shortcut_text))
        .text_size(crate::typography::ui_text_size(11.0))
        .font_weight(gpui::FontWeight::BOLD)
        .whitespace_nowrap()
        .child(label.into())
}

/// Horizontal percentage meter used by compact status panels.
pub fn meter(percent: f32, color: ColorRgba, cx: &gpui::App) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .w_full()
        .h(px(7.0))
        .flex_shrink_0()
        .bg(to_hsla(ui.mon_track))
        .child(
            div()
                .h_full()
                .w(relative((percent / 100.0).clamp(0.0, 1.0)))
                .bg(to_hsla(color)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{Theme, ThemeMode};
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

}
