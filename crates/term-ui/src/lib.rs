//! Shared MetroTerm GPUI components; business state and actions stay with callers,
//! while generic event plumbing lives in [`event`].
use gpui::{Hsla, rgba};
use term_theme::ColorRgba;

pub mod button;
pub mod caret;
pub mod checkbox;
pub mod design;
pub mod dialog;
pub mod event;
pub mod form;
pub mod icon;
pub mod menu;
pub mod motion;
pub mod panel;
pub mod scrollbar;
pub mod select;
pub mod slider;
pub mod status;
pub mod switch;
pub mod tab;
pub mod table;
pub mod tooltip;
// Historical module path: the implementation now lives under `event/`, but
// `term_ui::ime` keeps working for existing callers.
pub use event::ime;
pub use button::Button;
pub use caret::{CaretBlink, CaretFocus, caret_visible, selection_range, visible_selection};
pub use checkbox::Checkbox;
pub use design::{
    METRO_DIALOG_FOOTER_HEIGHT, METRO_DIALOG_HORIZONTAL_INSET, METRO_DIALOG_TITLE_HEIGHT,
    METRO_SEGMENTED_HEIGHT, MetroDesignColors, MetroDesignMetrics, MetroDesignTokens,
};
pub use dialog::{
    Dialog, DialogBody, DialogBorder, DialogContent, DialogFooter, DialogPaddedContent,
    DialogScrollContent, DialogTitlebar, InfoRow, dialog_surface,
};
pub use form::{
    FORM_CARET_HEIGHT, FORM_CARET_WIDTH, Fieldset, FormHint, FormLabel, FormPreview,
    FormField, FormSection, FormTextColors, METRO_COMPACT_FORM_HEIGHT,
    METRO_HINT_TEXT_SIZE, EditableTextColors, Radio, ScrollingTextHitbox,
    SegmentedGroup, SegmentedOption, TextViewport, ValueHistory, form_field_surface, passwd,
    render_form_text,
};
pub use icon::{IconAssets, IconName, create_icon, icon};
pub use ime::{ImeTextField, clamped_caret_bounds, ImeAnchor, estimated_text_width};
pub use menu::{
    METRO_MENU_ICON_SIZE, METRO_MENU_PANEL_BORDER, METRO_MENU_PANEL_PADDING, METRO_MENU_ROW_HEIGHT,
    METRO_MENU_SEPARATOR_HEIGHT, METRO_POPUP_SHADOW_INSET, DragPreview, IconMenuRow, MenuPanel,
    MenuRow, MenuScrollContent, MenuSeparator, create_compact_menu_shadow,
    create_floating_menu_shadows, create_menu_panel_height, create_menu_panel_height_at_scale,
    create_popup_shadow,
};
pub use motion::{
    MIN_LOOP_PERIOD, light_sweep_bar, lighten, loop_motion, shimmer_highlights, shimmer_text,
    sweep_left,
};
pub use panel::{
    PANEL_FILTER_BAR_PADDING, PANEL_FILTER_ICON_SIZE, PANEL_FILTER_INPUT_HEIGHT,
    PanelFilterBar, PanelFilterIndicator, PanelFilterInput,
};
pub use scrollbar::{PanelScrollbar, ScrollbarGeometry, create_scrollbar_geometry};
pub use select::{
    METRO_SELECT_GAP, METRO_SELECT_MENU_PADDING, METRO_SELECT_ROW_HEIGHT, Select, SelectMenu,
    SelectOption, SelectPopup, SelectScrollState, select_indicator, select_menu_height,
    select_menu_height_at_scale, select_option, select_popup_rect, select_popup_rect_fit,
    select_requested_height, select_trigger_shell, select_value,
};
pub use slider::{
    SLIDER_THUMB_HEIGHT, SLIDER_THUMB_INSET, SLIDER_THUMB_WIDTH, Slider,
    slider_fraction_from_position,
};
pub use status::{Meter, StatusShortcutBadge, status_workspace_width_limit};
pub use switch::{
    SWITCH_HIT_PADDING, SWITCH_THUMB_SIZE, SWITCH_TRACK_HEIGHT, SWITCH_TRACK_INSET,
    SWITCH_TRACK_WIDTH, Switch,
};
pub use tab::{TabCloseButton, TabTitle, create_tab_bar, create_tab_item};
pub use table::{
    MetroTableColumn, TableCell, TableHeader, TableHeaderCell, TableResizer, TableRow,
};
pub(crate) mod input;

pub use input::{
    EditRun, ImeEdit, NumberField, NumberKeyAction, NumberStepperColors, TextEdit, TextField,
    edit_run_for_key,
    byte_to_utf16, clamped_selection, commit_ime_edit,
    ime_replacement_range,
    line_end, line_start, next_grapheme, next_word, previous_grapheme, previous_word,
    number_stepper_arrow_color, number_stepper_colors, render_number_value,
    utf16_range, utf16_to_byte,
};
pub use tooltip::{
    METRO_COMPACT_SHADOW_INSET, METRO_TOOLTIP_DELAY, MetroTooltip, create_compact_popup_shadow,
    dismiss_metro_tooltips, with_metro_table_tooltip, with_tooltip,
};

static UI_FONT_OVERRIDE: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);
static RESOLVED_UI_FONT: std::sync::RwLock<Option<(String, Option<gpui::SharedString>)>> =
    std::sync::RwLock::new(None);

/// Set the selected UI family without affecting terminal glyph fonts.
pub fn set_ui_font_family(font: Option<String>) {
    *UI_FONT_OVERRIDE.write().unwrap_or_else(|e| e.into_inner()) = font;
    *RESOLVED_UI_FONT.write().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Current explicit family, if one is selected.
#[must_use]
pub fn ui_font_family_override() -> Option<gpui::SharedString> {
    UI_FONT_OVERRIDE
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|font| gpui::SharedString::from(font.clone()))
}

/// Resolve an explicit family once per setting, falling back when it is not installed.
/// Setting the family again invalidates the cache so newly available fonts can be used.
pub fn resolve_ui_font_override(window: &gpui::Window) -> Option<gpui::SharedString> {
    let requested = ui_font_family_override()?;
    if let Some((name, result)) = RESOLVED_UI_FONT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        && name == requested.as_ref()
    {
        return result.clone();
    }
    let result = window
        .text_system()
        .all_font_names()
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case(requested.as_ref()))
        .map(gpui::SharedString::from);
    *RESOLVED_UI_FONT.write().unwrap_or_else(|e| e.into_inner()) =
        Some((requested.to_string(), result.clone()));
    result
}

/// Scale ordinary UI text independently of terminal glyphs.
static UI_FONT_SIZE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(13);

/// Update the UI base size; invalid settings are clamped to the compact layout range.
pub fn set_ui_font_size(size: u32) {
    UI_FONT_SIZE.store(size.clamp(10, 16), std::sync::atomic::Ordering::Relaxed);
}

/// Scale a default UI text size by the configured base size.
#[must_use]
pub fn ui_text_size(default: f32) -> gpui::Pixels {
    gpui::px(default * UI_FONT_SIZE.load(std::sync::atomic::Ordering::Relaxed) as f32 / 12.0)
}

/// Convert a theme RGBA token to the GPUI color representation.
#[must_use]
pub fn to_hsla(c: ColorRgba) -> Hsla {
    rgba(c.to_rgba_u32()).into()
}

/// Mask character rendered in password fields and used for caret/hit testing.
/// Keep this a single-byte character so masked offsets stay simple.
pub const PASSWORD_MASK: char = '*';

/// Masked display text for a password value.
#[must_use]
pub fn masked_text(value: &str) -> String {
    PASSWORD_MASK.to_string().repeat(value.chars().count())
}

/// Byte offset of `byte` in the masked display text for `value`.
#[must_use]
pub fn masked_offset(value: &str, byte: usize) -> usize {
    value[..byte].chars().count() * PASSWORD_MASK.len_utf8()
}

/// Horizontal inset shared by text inputs and select triggers. Leading icons
/// begin here; trailing icons end here.
pub const METRO_INPUT_INSET: f32 = 8.0;
/// Width of the leading/trailing icon slot inside an input. Trailing slots
/// right-align their icon so its edge matches the input's right inset.
pub const METRO_INPUT_ICON_BOX: f32 = 22.0;
/// Gap between a leading icon and the text inside a form control.
pub const METRO_INPUT_ICON_GAP: f32 = 6.0;

/// Small intra-field gap, used for tightly related label and input elements.
pub const METRO_SPACE_TIGHT: f32 = 4.0;
/// Default gap between adjacent actions or related elements.
pub const METRO_SPACE_RELATED: f32 = 8.0;
/// Gap between separate form groups in dialog bodies.
pub const METRO_SPACE_GROUP: f32 = 16.0;

#[cfg(test)]
mod public_create_api_tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn stateful_icon_and_geometry_functions_are_exported() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let _: Button = Button::primary("primary", &ui);
        let _: gpui::Stateful<gpui::Div> = select_trigger_shell("trigger", &ui, false);
        let _: SelectMenu = SelectMenu::new("menu", &ui);
        let _: SelectPopup = SelectPopup::at("popup", &ui, 0.0, 0.0, 148.0, 88.0);
        let _: gpui::Stateful<gpui::Div> = select_option("option", &ui, false);
        let _: Switch = Switch::new("switch", true, &ui);
        let _: gpui::Svg = create_icon(IconName::Folder, 14.0, to_hsla(ui.ink));
        assert!(select_menu_height(3) > 0.0);
        assert_eq!(
            select_requested_height(3, None),
            select_menu_height(3)
        );
        let _: (f32, f32, f32, bool) = select_popup_rect(0.0, 0.0, 100.0, 26.0, 50.0, 500.0);
    }

    #[test]
    fn div_constructors_are_exported_with_create_names() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let _: DialogBody = DialogBody::new();
        let _: DialogContent = DialogContent::new();
        let _: DialogFooter = DialogFooter::new(&ui);
        let _: DialogTitlebar = DialogTitlebar::embedded(&ui, "Category", "Title", gpui::div());
        let _: DialogPaddedContent = DialogPaddedContent::new();
        let _: Dialog = Dialog::embedded(&ui, "Category", "Title").padded();
        let _: DragPreview = DragPreview::new("Example", IconName::Folder, &ui);
        let _: MenuSeparator = MenuSeparator::new(&ui);
        let _: FormSection = FormSection::new();
        let _: FormField = FormField::new(&ui);
        let _: FormLabel = FormLabel::new("Label", &ui);
        let _: FormHint = FormHint::new("Hint", &ui);
        let _: Fieldset = Fieldset::new("Category", &ui);
        let _: FormPreview = FormPreview::new(&ui);
        let _: SegmentedGroup = SegmentedGroup::new(&ui);
        let _: Slider = Slider::readonly("readonly-slider", "Value", &ui);
    }
}
