//! Reusable form presentation, independent of preference state and actions.
mod group;
mod masked;
mod select;
mod viewport;

#[cfg(test)]
mod tests;

pub use group::{
    COMPACT_FORM_HEIGHT, HINT_TEXT_SIZE, FormField, form_error, form_hint, form_label,
    form_preview, form_row, form_section, input_icon_slot, settings_fieldset,
};
pub use masked::{PASSWORD_MASK, masked_offset, masked_text};
pub use select::{
    Choice, MultiSelect, SELECT_GAP, SELECT_MENU_PADDING, SELECT_ROW_HEIGHT, Select,
    SelectTriggerConfig, positioned_select_menu,
    select_indicator, select_menu, select_menu_height, select_menu_height_at_scale, select_option,
    select_popup_rect, select_popup_rect_fit, select_requested_height, select_rows, select_trigger,
    select_trigger_configured, select_value,
};
pub use viewport::{
    FORM_CARET_HEIGHT, FORM_CARET_WIDTH, TextViewport, render_editable_text, render_form_text,
    scrolling_text_hitbox,
};

mod editor;
pub use editor::{InputEvent, TextInput, TextMode, edit_text, clamp_selection};
mod input;
pub use input::{Input, PasswordInput};
mod choice;
pub use choice::*;
mod number_input;
pub(crate) mod actions;
pub mod ime;
mod select_scroll;
pub use select_scroll::*;
pub use number_input::{NumberInput, NumberActivation, NumberEdit, NumberHover, NumberPart};
mod combobox;
pub use combobox::Combobox;
