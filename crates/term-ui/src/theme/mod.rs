//! Shared semantic design variables for TermX components.
//!
//! `term-theme` remains the single source of palette values; this module
//! names only the visual roles reusable UI actually reads, without owning
//! application state. One palette, one home (Ely `theme` chapter): roles
//! nobody resolves are not kept as a second naming layer over `UiTokens`.
use term_theme::{ColorRgba, ThemeMode, UiTokens};

/// The single application-wide UI palette, shared by workspaces and popup windows.
pub struct Theme { pub mode: ThemeMode, pub ui: UiTokens }
impl gpui::Global for Theme {}
impl Theme {
    pub fn get(cx: &gpui::App) -> &Self { cx.global::<Self>() }
    pub fn set(mode: ThemeMode, cx: &mut gpui::App) {
        if cx.try_global::<Self>().is_some_and(|theme| theme.mode == mode) { return; }
        cx.set_global(Self { mode, ui: term_theme::Theme::for_mode(mode).ui });
        cx.refresh_windows();
    }
}

/// Theme-resolved semantic colors for the roles components read: surfaces,
/// borders, control hover, floating shadows, and the primary/danger button
/// tones. Identical names are used in all three modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesignColors {
    pub surface_control: ColorRgba,
    pub surface_overlay: ColorRgba,
    pub border_control: ColorRgba,
    pub border_focus: ColorRgba,
    pub border_overlay: ColorRgba,
    pub border_window: ColorRgba,
    pub control_hover: ColorRgba,
    pub overlay_shadow: ColorRgba,
    pub primary_bg: ColorRgba,
    pub primary_text: ColorRgba,
    pub primary_hover: ColorRgba,
    pub danger_bg: ColorRgba,
    pub danger_text: ColorRgba,
    pub danger_hover: ColorRgba,
    pub shortcut_bg: ColorRgba,
    pub shortcut_text: ColorRgba,
}

impl DesignColors {
    /// Resolve semantic roles from an existing palette, including caller overrides.
    #[must_use]
    pub fn from_ui(cx: &gpui::App) -> Self { Self::resolve(Theme::get(cx).ui) }

    const fn resolve(ui: UiTokens) -> Self {
        Self {
            surface_control: ui.control_bg,
            surface_overlay: ui.menu_bg,
            border_control: ui.control_line,
            border_focus: ui.control_focus,
            border_overlay: ui.menu_line,
            border_window: ui.window_border,
            control_hover: ui.control_hover,
            overlay_shadow: ui.menu_shadow,
            primary_bg: ui.primary_button_bg,
            primary_text: ui.primary_button_ink,
            primary_hover: ui.primary_button_hover_bg,
            danger_bg: ui.danger_button_bg,
            // Danger confirmation uses white in all modes; UiTokens::danger_button_ink
            // has other uses and is intentionally black in Light.
            danger_text: ColorRgba::rgb(0xffffff),
            danger_hover: ColorRgba::rgb(0x9f253b),
            shortcut_bg: ui.status_prefix_bg,
            shortcut_text: ui.status_prefix_ink,
        }
    }
}

/// Segmented single-choice track height in logical pixels.
pub const SEGMENTED_HEIGHT: f32 = 28.0;
/// Standard title and fixed footer heights in logical pixels.
pub const DIALOG_TITLE_HEIGHT: f32 = 30.0;
pub const DIALOG_FOOTER_HEIGHT: f32 = 44.0;
/// Horizontal padding in dialog content and footer.
pub const DIALOG_HORIZONTAL_INSET: f32 = 20.0;

/// Convert a theme RGBA token to the GPUI color representation.
#[must_use]
pub fn to_hsla(c: ColorRgba) -> gpui::Hsla {
    gpui::rgba(c.to_rgba_u32()).into()
}

/// Horizontal inset shared by text inputs and select triggers. Leading icons
/// begin here; trailing icons end here.
pub const INPUT_INSET: f32 = 8.0;
/// Width of the leading/trailing icon slot inside an input. Trailing slots
/// right-align their icon so its edge matches the input's right inset.
pub const INPUT_ICON_BOX: f32 = 22.0;
/// Gap between a leading icon and the text inside a form control.
pub const INPUT_ICON_GAP: f32 = 6.0;

/// Small intra-field gap, used for tightly related label and input elements.
pub const SPACE_TIGHT: f32 = 4.0;
/// Default gap between adjacent actions or related elements.
pub const SPACE_RELATED: f32 = 8.0;
/// Gap between separate form groups in dialog bodies.
pub const SPACE_GROUP: f32 = 16.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_roles_resolve_from_each_theme_without_a_second_palette() {
        for mode in ThemeMode::ALL {
            let ui = term_theme::Theme::for_mode(mode).ui;
            let colors = DesignColors::resolve(ui);
            assert_eq!(colors.surface_control, ui.control_bg);
            assert_eq!(colors.surface_overlay, ui.menu_bg);
            assert_eq!(colors.border_focus, ui.control_focus);
            assert_eq!(colors.overlay_shadow, ui.menu_shadow);
            assert_eq!(colors.shortcut_bg, ui.status_prefix_bg);
            assert_eq!(colors.danger_text, ColorRgba::rgb(0xffffff));
        }
        let dark = DesignColors::resolve(UiTokens::dark());
        let gold = DesignColors::resolve(UiTokens::gold());
        assert_ne!(dark.primary_bg, gold.primary_bg);
    }
}
