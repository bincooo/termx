//! Reusable form presentation, independent of preference state and actions.
use crate::{IconName, MetroDesignColors, create_icon, to_hsla, with_tooltip};
use gpui::{
    App, Bounds, BoxShadow, ClickEvent, Div, DispatchPhase, ElementId, HighlightStyle,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, SharedString, StatefulInteractiveElement, StyleRefinement,
    Styled, StyledText, TextRun, Window,
    canvas, div, fill, point, prelude::FluentBuilder, prelude::Refineable, px, relative, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use term_theme::UiTokens;

/// Font size used for secondary explanatory text in compact forms.
pub const METRO_HINT_TEXT_SIZE: f32 = 11.0;

/// Height shared by compact input fields and dialog actions.
pub const METRO_COMPACT_FORM_HEIGHT: f32 = 26.0;

/// Fieldset with a real gap in the top border for the title. The line is
/// built from separate segments so it cannot show through text in any theme.
/// Children form the fieldset body.
#[derive(gpui::IntoElement)]
pub struct Fieldset {
    title: SharedString,
    ui: UiTokens,
    line: Hsla,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
}

impl Fieldset {
    pub fn new(title: impl Into<SharedString>, ui: &UiTokens) -> Self {
        Self {
            title: title.into(),
            ui: *ui,
            line: to_hsla(ui.control_line),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for Fieldset {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Fieldset {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for Fieldset {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let line = self.line;
        let mut section = FormSection::new()
            .border_l_1()
            .border_r_1()
            .border_b_1()
            .border_color(line)
            .p(px(12.0));
        section.extend(self.children);
        let mut el = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .items_center()
                    .child(div().w(px(12.0)).h(px(1.0)).flex_shrink_0().bg(line))
                    .child(
                        FormLabel::new(self.title.as_ref().to_uppercase(), &self.ui)
                            .px(px(4.0))
                            .flex_shrink_0(),
                    )
                    .child(div().flex_1().h(px(1.0)).bg(line))
                    .child(
                        div()
                            .absolute()
                            .top(relative(0.5))
                            .bottom_0()
                            .left_0()
                            .w(px(1.0))
                            .bg(line),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(relative(0.5))
                            .bottom_0()
                            .right_0()
                            .w(px(1.0))
                            .bg(line),
                    ),
            )
            .child(section);
        el.style().refine(&self.style);
        el
    }
}

/// Left-aligned form group with a small label-to-control gap.
#[derive(gpui::IntoElement)]
pub struct FormSection {
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
}

impl FormSection {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Default for FormSection {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for FormSection {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for FormSection {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for FormSection {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut el = div()
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(crate::METRO_SPACE_TIGHT));
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// A muted, consistently sized form field label.
#[derive(gpui::IntoElement)]
pub struct FormLabel {
    text: SharedString,
    ink: Hsla,
    style: StyleRefinement,
}

impl FormLabel {
    pub fn new(text: impl Into<SharedString>, ui: &UiTokens) -> Self {
        Self {
            text: text.into(),
            ink: to_hsla(ui.muted),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for FormLabel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for FormLabel {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut el = div()
            .text_size(crate::ui_text_size(12.0))
            .text_color(self.ink)
            .child(self.text);
        el.style().refine(&self.style);
        el
    }
}

/// Secondary explanatory text for a form field or group.
#[derive(gpui::IntoElement)]
pub struct FormHint {
    text: SharedString,
    ink: Hsla,
    style: StyleRefinement,
}

impl FormHint {
    pub fn new(text: impl Into<SharedString>, ui: &UiTokens) -> Self {
        Self {
            text: text.into(),
            ink: to_hsla(ui.muted),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for FormHint {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for FormHint {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut el = div()
            .text_size(crate::ui_text_size(METRO_HINT_TEXT_SIZE))
            .text_color(self.ink)
            .child(self.text);
        el.style().refine(&self.style);
        el
    }
}

/// Layout frame around a single input control: an optional label, the
/// control itself, and a hint or validation-error line, with
/// disabled/readonly presentation applied to the control area. Controls
/// stay leaf elements (`NumberField`, `Select`,
/// `Switch`, …); validation decisions stay with the host — FormField
/// only renders the resulting hint/error text and blocks pointer
/// activation while disabled or readonly (keyboard/IME edit gating
/// remains the host's responsibility).
#[derive(gpui::IntoElement)]
pub struct FormField {
    ui: UiTokens,
    label: Option<SharedString>,
    hint: Option<SharedString>,
    error: Option<SharedString>,
    error_ink: Hsla,
    required: bool,
    disabled: bool,
    readonly: bool,
    label_width: Option<Pixels>,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
}

impl FormField {
    pub fn new(ui: &UiTokens) -> Self {
        Self {
            ui: *ui,
            label: None,
            hint: None,
            error: None,
            error_ink: to_hsla(MetroDesignColors::from_ui(ui).danger_bg),
            required: false,
            disabled: false,
            readonly: false,
            label_width: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// Label above the control (or left of it with `.horizontal(..)`).
    pub fn label(mut self, text: impl Into<SharedString>) -> Self {
        self.label = Some(text.into());
        self
    }

    /// Secondary explanatory text under the control; hidden while an
    /// error is present. Empty text clears the hint.
    pub fn hint(mut self, text: impl Into<SharedString>) -> Self {
        self.hint = nonempty_shared(text.into());
        self
    }

    /// Validation error under the control, in danger ink; takes
    /// precedence over the hint. Empty text clears the error.
    pub fn error(mut self, text: impl Into<SharedString>) -> Self {
        self.error = nonempty_shared(text.into());
        self
    }

    /// Marks the label with a danger `*`.
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Dims the control area and blocks pointer activation.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Blocks pointer activation without dimming; the host still owns
    /// keyboard/IME edit gating.
    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    /// Horizontal layout: a label column of `label_width` left of the
    /// control and its hint/error line.
    pub fn horizontal(mut self, label_width: Pixels) -> Self {
        self.label_width = Some(label_width);
        self
    }
}

fn nonempty_shared(text: SharedString) -> Option<SharedString> {
    if text.as_ref().is_empty() {
        None
    } else {
        Some(text)
    }
}

impl Styled for FormField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for FormField {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for FormField {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let label_row = self.label.as_ref().map(|text| {
            let label = FormLabel::new(text.clone(), &self.ui);
            if self.required {
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(label)
                    .child(
                        div()
                            .text_size(crate::ui_text_size(12.0))
                            .text_color(self.error_ink)
                            .child("*"),
                    )
                    .into_any_element()
            } else {
                label.into_any_element()
            }
        });
        let below_row = if let Some(error) = &self.error {
            Some(
                div()
                    .text_size(crate::ui_text_size(METRO_HINT_TEXT_SIZE))
                    .text_color(self.error_ink)
                    .child(error.clone())
                    .into_any_element(),
            )
        } else if let Some(hint) = &self.hint {
            Some(FormHint::new(hint.clone(), &self.ui).into_any_element())
        } else {
            None
        };
        let mut control = div().relative().w_full().flex().flex_col();
        if self.disabled {
            control = control.opacity(0.55);
        }
        for child in self.children {
            control = control.child(child);
        }
        if self.disabled || self.readonly {
            control = control.child(
                div()
                    .absolute()
                    .inset_0()
                    .on_mouse_down(MouseButton::Left, crate::event::mouse::stop_mouse_down),
            );
        }
        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(crate::METRO_SPACE_TIGHT))
            .child(control);
        if let Some(below) = below_row {
            column = column.child(below);
        }
        let mut root = match self.label_width {
            Some(width) => {
                column = column.w_full();
                let mut el = div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .gap(px(crate::METRO_SPACE_TIGHT));
                if let Some(label) = label_row {
                    el = el.child(div().w(width).flex_shrink_0().child(label));
                }
                el.child(div().flex_1().min_w(px(0.0)).child(column))
            }
            None => {
                let mut el = div().w_full().flex_shrink_0().flex().flex_col().gap(px(crate::METRO_SPACE_TIGHT));
                if let Some(label) = label_row {
                    el = el.child(label);
                }
                el.child(column)
            }
        };
        root.style().refine(&self.style);
        root
    }
}

/// Password input shell: the compact text-field surface with a trailing
/// visibility-eye slot fused in. Child order is the IME anchor (when
/// `ime_anchor` is `Some`), then `content` (the caller-rendered text,
/// already flex_1-sized), then the eye; `on_toggle` flips the caller's own
/// visibility flag. Focus/selection mouse-down handling is chained by the
/// caller on the returned shell, as with any other text field.
pub fn passwd(
    id: impl Into<ElementId>,
    eye_id: impl Into<ElementId>,
    show: bool,
    ui: &UiTokens,
    focused: bool,
    ime_anchor: Option<gpui::AnyElement>,
    content: impl IntoElement,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let mut el = form_field_surface(
        div()
            .id(id)
            .relative()
            .min_w_0()
            .flex_shrink_0()
            .px(px(crate::METRO_INPUT_INSET)),
        ui,
        focused,
    )
    .flex()
    .items_center()
    .overflow_hidden()
    .cursor_text()
    .text_size(crate::ui_text_size(12.0))
    .text_color(to_hsla(ui.ink))
    .h(px(METRO_COMPACT_FORM_HEIGHT));
    if let Some(anchor) = ime_anchor {
        el = el.child(anchor);
    }
    el.child(content).child(
        div()
            .id(eye_id)
            .w(px(crate::METRO_INPUT_ICON_BOX))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, crate::event::mouse::stop_mouse_down)
            .on_click(on_toggle)
            .child(create_icon(
                if show { IconName::Eye } else { IconName::EyeOff },
                14.0,
                to_hsla(if show { ui.ink } else { ui.muted }),
            )),
    )
}

/// Compact, square-cornered single-choice control track. Add two or more
/// [`SegmentedOption`] children; the caller owns the selected value.
#[derive(gpui::IntoElement)]
pub struct SegmentedGroup {
    line: Hsla,
    track: Hsla,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
}

impl SegmentedGroup {
    pub fn new(ui: &UiTokens) -> Self {
        Self {
            line: to_hsla(ui.segmented_line),
            track: to_hsla(ui.segmented_track),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for SegmentedGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for SegmentedGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for SegmentedGroup {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .w_full()
            .h(px(crate::METRO_SEGMENTED_HEIGHT))
            .flex_shrink_0()
            .p(px(2.0))
            .border_1()
            .border_color(self.line)
            .bg(self.track)
            .flex()
            .items_stretch();
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// An option in a compact segmented control. Only attach an action when
/// constructed enabled; callers may supply any number of children or labels.
#[derive(gpui::IntoElement)]
pub struct SegmentedOption {
    id: ElementId,
    selected: bool,
    enabled: bool,
    ink: Hsla,
    selected_bg: Hsla,
    selected_line: Hsla,
    shadow_color: Hsla,
    hover: Hsla,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl SegmentedOption {
    pub fn new(id: impl Into<ElementId>, selected: bool, enabled: bool, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            selected,
            enabled,
            ink: to_hsla(if selected {
                ui.segmented_selected_ink
            } else {
                ui.control_text
            }),
            selected_bg: to_hsla(ui.segmented_selected),
            selected_line: to_hsla(ui.segmented_selected_line),
            shadow_color: to_hsla(ui.menu_shadow.with_alpha(20)),
            hover: to_hsla(ui.hover),
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for SegmentedOption {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for SegmentedOption {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for SegmentedOption {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let hover = self.hover;
        let selected = self.selected;
        let enabled = self.enabled;
        let mut el = div()
            .id(self.id)
            .flex_auto()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(4.0))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_size(crate::ui_text_size(12.0))
            .text_color(self.ink)
            .when(selected, |el| {
                el.bg(self.selected_bg)
                    .border_1()
                    .border_color(self.selected_line)
                    .shadow(vec![BoxShadow {
                        color: self.shadow_color,
                        offset: point(px(0.0), px(1.0)),
                        blur_radius: px(2.0),
                        spread_radius: px(0.0),
                        inset: false,
                    }])
            })
            .when(enabled, |el| {
                el.cursor_pointer()
                    .when(!selected, |el| el.hover(move |style| style.bg(hover)))
            })
            .when(!enabled, |el| el.opacity(0.55));
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}

/// A bordered, theme-aware preview area for form content.
#[derive(gpui::IntoElement)]
pub struct FormPreview {
    bg: Hsla,
    line: Hsla,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
}

impl FormPreview {
    pub fn new(ui: &UiTokens) -> Self {
        Self {
            bg: to_hsla(ui.control_bg),
            line: to_hsla(ui.control_line),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for FormPreview {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for FormPreview {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for FormPreview {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut el = div()
            .w_full()
            .px(px(10.0))
            .py(px(8.0))
            .bg(self.bg)
            .border_1()
            .border_color(self.line)
            .flex()
            .flex_col()
            .gap(px(4.0));
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}
#[cfg(test)]
mod segmented_tests {
    use super::*;
    use term_theme::MetroThemeMode;

    #[test]
    fn compact_segmented_controls_support_two_or_more_equal_options() {
        for mode in MetroThemeMode::ALL {
            let ui = term_theme::MetroTheme::for_mode(mode).ui;
            for count in [2_usize, 3, 4, 5] {
                let group = SegmentedGroup::new(&ui).children((0..count).map(|index| {
                    SegmentedOption::new(("segmented-test", index), index == 1, true, &ui)
                        .child("Option")
                }));
                assert_eq!(group.children.len(), count);
                assert_eq!(group.line, to_hsla(ui.segmented_line));
                assert_eq!(group.track, to_hsla(ui.segmented_track));
                assert!(group.style.corner_radii.top_left.is_none());
                for index in 0..count {
                    let option =
                        SegmentedOption::new(("style-test", index), index == 1, true, &ui);
                    assert_eq!(option.selected, index == 1);
                    assert!(option.enabled);
                    assert_eq!(
                        option.ink,
                        to_hsla(if index == 1 {
                            ui.segmented_selected_ink
                        } else {
                            ui.control_text
                        })
                    );
                    assert!(option.style.padding.left.is_none());
                }
            }
            let disabled = SegmentedOption::new("disabled", true, false, &ui);
            assert!(!disabled.enabled);
        }
    }
}

/// Width of the insertion caret in application form fields.
pub const FORM_CARET_WIDTH: f32 = 2.0;
/// Height of the insertion caret in application form fields.
pub const FORM_CARET_HEIGHT: f32 = 14.0;

/// Colors for the shared form-text painter ([`render_form_text`]): the base
/// text color, caret color, selection quad color and selected-run color.
/// Text fields and number fields resolve these through one place
/// ([`FormTextColors::from_ui`] or an explicit struct literal) so the
/// selected-text style is identical everywhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormTextColors {
    pub text: Hsla,
    pub caret: Hsla,
    pub selection: Hsla,
    pub selection_text: Hsla,
}

impl FormTextColors {
    /// Theme-resolved colors for the standard form text field.
    #[must_use]
    pub fn from_ui(ui: &UiTokens) -> Self {
        Self {
            text: to_hsla(ui.ink),
            caret: to_hsla(ui.caret),
            selection: to_hsla(ui.control_focus),
            selection_text: to_hsla(ui.ink),
        }
    }
}

/// Draw caret and selection without changing the layout of the shaped text.
/// The selected run is recolored with `colors.selection_text` on top of the
/// `colors.selection` quad, so text fields and number fields share exactly one
/// selected-text style; unselected glyphs keep `colors.text`. The quad's height
/// is the shaped line's ascent + descent, centered in the canvas bounds, so it
/// leaves the line-height padding above and below the glyphs (and never fills
/// the field height when a container stretches this element, as in number
/// fields).
pub fn render_form_text(
    text: String,
    cursor: usize,
    selection: Option<(usize, usize)>,
    caret_visible: bool,
    colors: FormTextColors,
) -> gpui::Div {
    // Normalize and clamp the span so the quad and the colored run always
    // cover exactly the same glyphs (byte offsets on char boundaries).
    let clamped = selection.and_then(|(a, b)| {
        let (mut lo, mut hi) = if a <= b { (a, b) } else { (b, a) };
        lo = lo.min(text.len());
        hi = hi.min(text.len());
        while lo > 0 && !text.is_char_boundary(lo) {
            lo -= 1;
        }
        while hi > 0 && !text.is_char_boundary(hi) {
            hi -= 1;
        }
        (lo < hi).then_some((lo, hi))
    });
    let paint_text = text.clone();
    div()
        .relative()
        .flex_shrink_0()
        .min_w(px(FORM_CARET_WIDTH))
        .min_h(px(FORM_CARET_HEIGHT))
        .text_color(colors.text)
        .when(clamped.is_some() || caret_visible, |el| {
            el.child(
                canvas(
                    move |_, window, _| {
                        let style = window.text_style();
                        let run = TextRun {
                            len: paint_text.len(),
                            font: style.font(),
                            color: colors.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(
                            SharedString::from(paint_text.clone()),
                            style.font_size.to_pixels(window.rem_size()),
                            &[run],
                            None,
                        );
                        (
                            line.x_for_index(cursor),
                            clamped.map(|(a, b)| (line.x_for_index(a), line.x_for_index(b))),
                            line.ascent + line.descent,
                        )
                    },
                    move |bounds, (x, selected, text_height), window, _| {
                        if let Some((a, b)) = selected {
                            let height = text_height.min(bounds.size.height);
                            let y = bounds.origin.y + (bounds.size.height - height) / 2.0;
                            window.paint_quad(fill(
                                window.pixel_snap_bounds(Bounds::new(
                                    point(bounds.origin.x + a, y),
                                    size(b - a, height),
                                )),
                                colors.selection,
                            ));
                        } else if caret_visible {
                            let y = bounds.origin.y
                                + (bounds.size.height - px(FORM_CARET_HEIGHT)) / 2.0;
                            window.paint_quad(fill(
                                window.pixel_snap_bounds(Bounds::new(
                                    point(bounds.origin.x + x, y),
                                    size(px(FORM_CARET_WIDTH), px(FORM_CARET_HEIGHT)),
                                )),
                                colors.caret,
                            ));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        })
        .child(match clamped {
            Some((a, b)) => StyledText::new(text.clone())
                .with_highlights([(
                    a..b,
                    HighlightStyle {
                        color: Some(colors.selection_text),
                        ..Default::default()
                    },
                )])
                .into_any_element(),
            None => text.into_any_element(),
        })
}

/// Colors used by `TextField`'s editable-text painter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditableTextColors {
    pub text: Hsla,
    pub caret: Hsla,
    pub selection: Hsla,
    pub selection_text: Hsla,
    pub placeholder: Hsla,
}

impl EditableTextColors {
    /// Theme-resolved colors for the standard editable text field.
    #[must_use]
    pub fn from_ui(ui: &UiTokens) -> Self {
        Self {
            text: to_hsla(ui.ink),
            caret: to_hsla(ui.caret),
            selection: to_hsla(ui.control_focus),
            selection_text: to_hsla(ui.ink),
            placeholder: to_hsla(ui.placeholder),
        }
    }

    /// The painter colors shared with number fields (placeholder excluded).
    #[must_use]
    pub fn form_colors(&self) -> FormTextColors {
        FormTextColors {
            text: self.text,
            caret: self.caret,
            selection: self.selection,
            selection_text: self.selection_text,
        }
    }
}

/// Painter content for `TextField`: while focused and showing the live
/// text, draw the selection/caret via the shared form text painter;
/// otherwise render the supplied display value (placeholder/translated text).
pub(crate) fn editable_text_content(
    text: &str,
    display: &str,
    focused: bool,
    cursor: usize,
    selection: Option<(usize, usize)>,
    caret_visible: bool,
    colors: EditableTextColors,
) -> Div {
    if !focused || text != display {
        let result = div().child(display.to_string());
        return if text.is_empty() && !display.is_empty() {
            result.text_color(colors.placeholder)
        } else {
            result
        };
    }
    render_form_text(
        text.to_string(),
        cursor,
        selection,
        caret_visible,
        colors.form_colors(),
    )
}

#[cfg(test)]
mod editable_text_tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    fn colors() -> EditableTextColors {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        EditableTextColors::from_ui(&ui)
    }

    #[test]
    fn editable_text_uses_placeholder_color_when_empty_and_unfocused() {
        let colors = colors();
        let mut view = editable_text_content("", "Filter sessions", false, 0, None, false, colors);
        assert_eq!(view.style().text.color, Some(colors.placeholder));
    }

    #[test]
    fn editable_text_renders_live_value_when_focused() {
        let colors = colors();
        let mut view = editable_text_content("abc", "abc", true, 3, Some((0, 3)), true, colors);
        assert_eq!(view.style().text.color, Some(colors.text));
    }
}

/// Square single-choice indicator and optional label; the caller owns
/// selection and attaches the action with `.on_click(...)`.
#[derive(gpui::IntoElement)]
pub struct Radio {
    id: ElementId,
    selected: bool,
    label: &'static str,
    box_bg: Hsla,
    box_line: Hsla,
    focus: Hsla,
    hover: Hsla,
    dot: Hsla,
    label_ink: Hsla,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    tip: Option<(SharedString, UiTokens)>,
}

impl Radio {
    pub fn new(id: impl Into<ElementId>, selected: bool, label: &'static str, ui: &UiTokens) -> Self {
        let colors = crate::MetroDesignColors::from_ui(ui);
        Self {
            id: id.into(),
            selected,
            label,
            box_bg: to_hsla(ui.control_bg),
            box_line: to_hsla(if selected {
                ui.control_focus
            } else {
                ui.control_line
            }),
            focus: to_hsla(colors.border_focus),
            hover: to_hsla(colors.control_hover),
            dot: to_hsla(ui.radio_dot),
            label_ink: to_hsla(if selected { ui.ink } else { ui.sender_controls_ink }),
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
            tip: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn tooltip(mut self, tip: impl Into<SharedString>, ui: &UiTokens) -> Self {
        self.tip = Some((tip.into(), *ui));
        self
    }
}

impl ParentElement for Radio {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Radio {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for Radio {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let focus = self.focus;
        let hover = self.hover;
        let selected = self.selected;
        let dot = self.dot;
        let mut el = div()
            .id(self.id)
            .px(px(3.0))
            .h(px(22.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .hover(move |s| s.bg(hover))
            .cursor_pointer()
            .child(
                div()
                    .size(px(14.0))
                    .bg(self.box_bg)
                    .border_1()
                    .border_color(self.box_line)
                    .hover(move |s| s.border_color(focus))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |el| el.child(div().size(px(6.0)).bg(dot))),
            )
            .when(!self.label.is_empty(), |el| {
                el.child(
                    div()
                        .h_full()
                        .line_height(px(22.0))
                        .text_size(crate::ui_text_size(12.0))
                        .text_color(self.label_ink)
                        .child(self.label),
                )
            });
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        match self.tip {
            Some((tip, ui)) => with_tooltip(el, tip, &ui).into_any_element(),
            None => el.into_any_element(),
        }
    }
}

type TextHitProbe = Option<(Bounds<Pixels>, gpui::ShapedLine, Pixels)>;

/// Persistent geometry for an editable single-line viewport. It contains no source text.
#[derive(Clone, Default)]
pub struct TextViewport(Rc<RefCell<TextViewportData>>);

#[derive(Default)]
struct TextViewportData {
    offset: Pixels,
    probe: TextHitProbe,
    /// A press started on this hitbox and has not ended yet; keeps the
    /// window-wide drag handlers (see `register_text_drag_handlers`) live.
    dragging: bool,
    /// Pointer x whose edge-scroll was already applied, so a repeated
    /// delivery of the same move cannot scroll twice for one position.
    drag_scroll_x: Option<Pixels>,
}

/// Per-field undo/redo history for value controls (switches, selects,
/// sliders, checkboxes, radios, segmented options): a clone-shared pair
/// of stacks (`past` for undo, `future` for redo), owned by the host per
/// field — the same resident-state pattern as [`TextViewport`]. Host
/// change handlers call [`record`](ValueHistory::record) with the value
/// about to be replaced (which clears the redo stack); the host's
/// Ctrl+Z route pops via [`undo`](ValueHistory::undo), pushes the
/// just-replaced current value via [`push_future`](ValueHistory::push_future),
/// and writes the restored value back through its own setter.
/// Ctrl+Shift+Z mirrors this via [`redo`](ValueHistory::redo) /
/// [`push_past`](ValueHistory::push_past).
struct ValueHistoryData<T> {
    past: Vec<T>,
    future: Vec<T>,
}

impl<T> Default for ValueHistoryData<T> {
    fn default() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
        }
    }
}

/// Maximum remembered steps per direction; older ones drop off the front.
const VALUE_HISTORY_CAP: usize = 100;

fn value_history_push<T>(stack: &mut Vec<T>, value: T) {
    stack.push(value);
    if stack.len() > VALUE_HISTORY_CAP {
        stack.remove(0);
    }
}

/// Clone-shared undo/redo stacks; see the type-level documentation.
#[derive(Clone)]
pub struct ValueHistory<T>(Rc<std::cell::RefCell<ValueHistoryData<T>>>);

impl<T> Default for ValueHistory<T> {
    fn default() -> Self {
        Self(Rc::new(std::cell::RefCell::new(
            ValueHistoryData::default(),
        )))
    }
}

impl<T> ValueHistory<T> {
    /// Creates an empty history.
    pub fn new() -> Self {
        Self::default()
    }

    /// Remembers `previous`, the value a change is about to replace.
    /// Recording a fresh change clears the redo stack.
    pub fn record(&self, previous: T) {
        let mut data = self.0.borrow_mut();
        value_history_push(&mut data.past, previous);
        data.future.clear();
    }

    /// Pops the most recent previous value, if any.
    pub fn undo(&self) -> Option<T> {
        self.0.borrow_mut().past.pop()
    }

    /// Pops the most recently undone value, if any.
    pub fn redo(&self) -> Option<T> {
        self.0.borrow_mut().future.pop()
    }

    /// Remembers the value an undo just replaced, for redo.
    pub fn push_future(&self, value: T) {
        value_history_push(&mut self.0.borrow_mut().future, value);
    }

    /// Remembers the value a redo just replaced, for undo.
    pub fn push_past(&self, value: T) {
        value_history_push(&mut self.0.borrow_mut().past, value);
    }

    /// Whether an undo step is available.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.0.borrow().past.is_empty()
    }

    /// Whether a redo step is available.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.0.borrow().future.is_empty()
    }

    /// Drops all remembered steps (e.g. when the host reloads its draft).
    pub fn clear(&self) {
        *self.0.borrow_mut() = ValueHistoryData::default();
    }
}

impl TextViewport {
    /// Position of a shaped UTF-8 byte index in the most recent viewport, for IME placement.
    pub fn bounds_for_index(&self, index: usize) -> Option<Bounds<Pixels>> {
        let data = self.0.borrow();
        let (bounds, line, origin) = data.probe.as_ref()?;
        let x = (*origin + line.x_for_index(index.min(line.len)))
            .max(bounds.left())
            .min(bounds.right() - px(1.0));
        Some(Bounds::new(
            point(x, bounds.top()),
            size(px(1.0), bounds.size.height),
        ))
    }
    /// Current horizontal scroll in logical pixels.
    pub fn offset(&self) -> Pixels {
        self.0.borrow().offset
    }
}

fn follow_caret(offset: Pixels, width: Pixels, text_width: Pixels, caret: Pixels) -> Pixels {
    let width = width.max(px(0.0));
    let max_offset = (text_width + px(FORM_CARET_WIDTH) - width).max(px(0.0));
    let mut next = offset.max(px(0.0)).min(max_offset);
    if caret < next {
        next = caret;
    }
    if caret + px(FORM_CARET_WIDTH) > next + width {
        next = caret + px(FORM_CARET_WIDTH) - width;
    }
    next.max(px(0.0)).min(max_offset)
}

/// Scroll offset for a drag whose pointer sits at window-x `x`: inside the
/// viewport nothing changes; beyond an edge the view scrolls by the overflow
/// amount, clamped to the text extent, so the selection can follow the
/// pointer into the off-screen text.
fn drag_scroll_offset(
    offset: Pixels,
    bounds: Bounds<Pixels>,
    text_width: Pixels,
    x: Pixels,
) -> Pixels {
    let max_offset = (text_width + px(FORM_CARET_WIDTH) - bounds.size.width).max(px(0.0));
    let offset = offset.max(px(0.0)).min(max_offset);
    if x > bounds.right() {
        (offset + (x - bounds.right())).min(max_offset)
    } else if x < bounds.left() {
        (offset - (bounds.left() - x)).max(px(0.0))
    } else {
        offset
    }
}

/// Byte index under a drag pointer at window-x `x`, first edge-scrolling the
/// viewport (and its hit-test probe) when `x` lies beyond the bounds.
/// Returns the index plus whether the offset changed.
fn drag_index(
    data: &mut TextViewportData,
    x: Pixels,
    align_right: bool,
) -> (Option<usize>, bool) {
    let Some((bounds, line, _)) = data.probe.clone() else {
        return (None, false);
    };
    let aligned = if align_right {
        (bounds.size.width - line.width - px(FORM_CARET_WIDTH)).max(px(0.0))
    } else {
        px(0.0)
    };
    let beyond_edge = x > bounds.right() || x < bounds.left();
    if !beyond_edge {
        data.drag_scroll_x = None;
    }
    let next_offset = if beyond_edge && data.drag_scroll_x == Some(x) {
        data.offset
    } else {
        drag_scroll_offset(data.offset, bounds, line.width, x)
    };
    let scrolled = next_offset != data.offset;
    if scrolled {
        data.offset = next_offset;
        data.probe = Some((bounds, line.clone(), bounds.left() + aligned - next_offset));
    }
    if beyond_edge {
        data.drag_scroll_x = Some(x);
    }
    (
        Some(line.closest_index_for_x(x - (bounds.left() + aligned - next_offset))),
        scrolled,
    )
}

/// Window-wide capture handlers that keep a text drag alive after the
/// pointer leaves the hitbox. Registered from the hitbox canvas paint while
/// `dragging` holds (the same paint-phase pattern the terminal scrollbar
/// drag uses): moves keep feeding `on_drag` with edge-scrolled indexes, and
/// the release — or a lost release, seen as a move with no button pressed —
/// ends the drag through `on_up` exactly once.
fn register_text_drag_handlers(
    viewport: TextViewport,
    align_right: bool,
    on_drag: Rc<dyn Fn(usize, &mut App)>,
    on_up: Rc<dyn Fn(&mut App)>,
    window: &mut Window,
) {
    let move_viewport = viewport.clone();
    let move_up = on_up.clone();
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
        if phase != DispatchPhase::Capture {
            return;
        }
        let mut data = move_viewport.0.borrow_mut();
        if !data.dragging {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            data.dragging = false;
            drop(data);
            move_up(cx);
            cx.stop_propagation();
            return;
        }
        let (pos, scrolled) = drag_index(&mut data, ev.position.x, align_right);
        drop(data);
        if scrolled {
            window.refresh();
        }
        if let Some(pos) = pos {
            on_drag(pos, cx);
            cx.stop_propagation();
        }
    });
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, cx| {
        if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
            return;
        }
        let was_dragging = {
            let mut data = viewport.0.borrow_mut();
            let was = data.dragging;
            data.dragging = false;
            was
        };
        if was_dragging {
            on_up(cx);
            cx.stop_propagation();
        }
    });
}

/// An editable viewport that clips its content and follows the caret horizontally.
/// Cursor and pointer indexes are UTF-8 byte offsets in `text`. A `None` cursor
/// leaves the viewport at its previous position. State is reusable across frames.
/// Pressing and dragging selects text through `on_drag`; the drag keeps
/// receiving moves after the pointer leaves the hitbox, and dragging past
/// either edge scrolls the viewport so the selection extends into the
/// off-screen text.
#[derive(gpui::IntoElement)]
pub struct ScrollingTextHitbox {
    id: ElementId,
    text: String,
    content: gpui::Div,
    align_right: bool,
    viewport: TextViewport,
    cursor: Option<usize>,
    style: StyleRefinement,
    on_down: Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App)>,
    on_drag: Rc<dyn Fn(usize, &mut App)>,
    on_up: Rc<dyn Fn(&mut App)>,
}

impl ScrollingTextHitbox {
    pub fn new(
        id: impl Into<ElementId>,
        text: String,
        content: gpui::Div,
        align_right: bool,
        viewport: TextViewport,
        cursor: Option<usize>,
    ) -> Self {
        Self {
            id: id.into(),
            text,
            content,
            align_right,
            viewport,
            cursor,
            style: StyleRefinement::default(),
            on_down: Rc::new(|_, _, _, _| {}),
            on_drag: Rc::new(|_, _| {}),
            on_up: Rc::new(|_| {}),
        }
    }

    pub fn on_down(
        mut self,
        handler: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_down = Rc::new(handler);
        self
    }

    pub fn on_drag(
        mut self,
        handler: impl Fn(usize, &mut App) + 'static,
    ) -> Self {
        self.on_drag = Rc::new(handler);
        self
    }

    pub fn on_up(mut self, handler: impl Fn(&mut App) + 'static) -> Self {
        self.on_up = Rc::new(handler);
        self
    }
}

impl Styled for ScrollingTextHitbox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for ScrollingTextHitbox {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            text,
            content,
            align_right,
            viewport,
            cursor,
            style,
            on_down,
            on_drag,
            on_up,
        } = self;
        let down_probe = viewport.clone();
        let move_probe = viewport.clone();
        let up_probe = viewport.clone();
        let paint_probe = viewport.clone();
        let paint_viewport = viewport.clone();
        let paint_text = text.clone();
        let paint_drag = on_drag.clone();
        let paint_up = on_up.clone();
        let offset = viewport.offset();
        let index_for = |state: &TextViewportData, x: Pixels| {
            state
                .probe
                .as_ref()
                .map(|(_, line, origin)| line.closest_index_for_x(x - *origin))
        };
        let mut el = div()
            .id(id)
            .relative()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .overflow_hidden()
            .flex()
            .items_center()
            .when(align_right, |el| el.justify_end())
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                let pos = index_for(&down_probe.0.borrow(), ev.position.x).unwrap_or(text.len());
                {
                    let mut data = down_probe.0.borrow_mut();
                    data.dragging = true;
                    data.drag_scroll_x = None;
                }
                on_down(pos, ev, window, cx);
                cx.stop_propagation();
            })
            .on_mouse_move(move |ev: &MouseMoveEvent, window, cx| {
                if !cx.has_active_drag() && ev.pressed_button == Some(MouseButton::Left) {
                    let (pos, scrolled) =
                        drag_index(&mut move_probe.0.borrow_mut(), ev.position.x, align_right);
                    if scrolled {
                        window.refresh();
                    }
                    if let Some(pos) = pos {
                        on_drag(pos, cx);
                        cx.stop_propagation();
                    }
                }
            })
            .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                if !cx.has_active_drag() {
                    up_probe.0.borrow_mut().dragging = false;
                    on_up(cx);
                    cx.stop_propagation();
                }
            })
            .on_click(crate::event::mouse::stop_click)
            .child(
                div()
                    .relative()
                    .left(-offset)
                    .flex_shrink_0()
                    .child(content),
            )
            .child(
                canvas(
                    move |bounds, window, _| {
                        let style = window.text_style();
                        let run = TextRun {
                            len: paint_text.len(),
                            font: style.font(),
                            color: style.color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(
                            SharedString::from(paint_text.clone()),
                            style.font_size.to_pixels(window.rem_size()),
                            &[run],
                            None,
                        );
                        (bounds, line)
                    },
                    move |_, (bounds, line), window, cx| {
                        let mut data = paint_probe.0.borrow_mut();
                        let aligned = if align_right {
                            (bounds.size.width - line.width - px(FORM_CARET_WIDTH)).max(px(0.0))
                        } else {
                            px(0.0)
                        };
                        // The current child is positioned with the offset from render; use that
                        // exact offset for hit-testing until the next refreshed frame.
                        data.probe = Some((bounds, line.clone(), bounds.left() + aligned - offset));
                        let next = if let Some(index) = cursor {
                            follow_caret(
                                data.offset,
                                bounds.size.width,
                                line.width,
                                line.x_for_index(index.min(line.len)),
                            )
                        } else {
                            data.offset.min(
                                (line.width + px(FORM_CARET_WIDTH) - bounds.size.width).max(px(0.0)),
                            )
                        };
                        if (next - data.offset).abs() > px(0.1) {
                            data.offset = next;
                            let handle = window.window_handle();
                            cx.defer(move |app| {
                                let _ = handle.update(app, |_, window, _| window.refresh());
                            });
                        }
                        if data.dragging {
                            register_text_drag_handlers(
                                paint_viewport.clone(),
                                align_right,
                                paint_drag.clone(),
                                paint_up.clone(),
                                window,
                            );
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        el.style().refine(&style);
        el
    }
}

/// Shared appearance for standard single-line form controls.
pub fn form_field_surface<E: StatefulInteractiveElement + Styled>(
    el: E,
    ui: &UiTokens,
    focused: bool,
) -> E {
    let colors = crate::MetroDesignColors::from_ui(ui);
    let bg = colors.surface_control;
    let line = if focused {
        colors.border_focus
    } else {
        colors.border_control
    };
    let hover_line = colors.border_focus;
    let hover_bg = colors.control_hover;
    el.bg(to_hsla(bg))
        .border_1()
        .border_color(to_hsla(line))
        .hover(move |s| s.border_color(to_hsla(hover_line)).bg(to_hsla(hover_bg)))
}

#[cfg(test)]
mod select_tests {
    use super::*;
    #[test]
    fn viewport_keeps_caret_visible_and_clamps_after_shrinking() {
        assert_eq!(
            follow_caret(px(0.0), px(100.0), px(300.0), px(300.0)),
            px(202.0)
        );
        assert_eq!(
            follow_caret(px(202.0), px(100.0), px(300.0), px(0.0)),
            px(0.0)
        );
        assert_eq!(
            follow_caret(px(200.0), px(100.0), px(40.0), px(40.0)),
            px(0.0)
        );
        assert_eq!(
            follow_caret(px(50.0), px(100.0), px(300.0), px(80.0)),
            px(50.0)
        );
    }

    #[test]
    fn drag_scroll_offset_follows_pointer_beyond_edges_and_clamps() {
        let bounds = Bounds::new(point(px(10.0), px(0.0)), size(px(100.0), px(20.0)));
        // Inside the viewport the offset is unchanged.
        assert_eq!(
            drag_scroll_offset(px(50.0), bounds, px(300.0), px(60.0)),
            px(50.0)
        );
        // 30px past the right edge (110) scrolls by the overflow.
        assert_eq!(
            drag_scroll_offset(px(50.0), bounds, px(300.0), px(140.0)),
            px(80.0)
        );
        // Far past the right edge clamps to text width + caret - viewport.
        assert_eq!(
            drag_scroll_offset(px(50.0), bounds, px(300.0), px(500.0)),
            px(202.0)
        );
        // 30px past the left edge (10) scrolls back by the overflow.
        assert_eq!(
            drag_scroll_offset(px(50.0), bounds, px(300.0), px(-20.0)),
            px(20.0)
        );
        assert_eq!(
            drag_scroll_offset(px(50.0), bounds, px(300.0), px(-500.0)),
            px(0.0)
        );
        // Text that fits never scrolls.
        assert_eq!(
            drag_scroll_offset(px(0.0), bounds, px(40.0), px(500.0)),
            px(0.0)
        );
    }

    #[test]
    fn settings_fieldset_returns_a_div() {
        let ui = term_theme::MetroTheme::for_mode(term_theme::MetroThemeMode::Dark).ui;
        let _: Fieldset = Fieldset::new("Category", &ui).child(gpui::div());
    }
}
