//! Reusable square-cornered actions. Callers own business actions and enablement.
//!
//! All controls here follow the component paradigm (see
//! `rules/STYLED.md`): a struct holds configuration resolved in `new`
//! (theme colors, geometry, handlers), builder methods store the rest,
//! and `RenderOnce` builds the element at render time. `Styled` /
//! `ParentElement` are implemented over the stored refinement / children
//! so callers can keep chaining styles and children; no prebuilt element
//! is held or delegated to.
use crate::{IconName, create_icon, to_hsla, with_tooltip};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, RenderOnce, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, div, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type MouseDownHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

/// Native GPUI compact button retaining caller-owned events and Metro colors.
#[derive(gpui::IntoElement)]
pub struct Button {
    id: ElementId,
    hover: Hsla,
    focus: Hsla,
    active: Option<Hsla>,
    hover_text: Option<Hsla>,
    tab_stop: bool,
    tip: Option<(SharedString, UiTokens)>,
    leading_icon: Option<(IconName, f32, Hsla)>,
    trailing_icon: Option<(IconName, f32, Hsla)>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<ClickHandler>,
    on_mouse_down: Option<(MouseButton, MouseDownHandler)>,
}

impl Button {
    /// Generic compact button from explicit Metro colors; the preset
    /// variants below resolve the same colors from `UiTokens`.
    pub fn new(id: impl Into<ElementId>, bg: Hsla, fg: Hsla, hover: Hsla, focus: Hsla) -> Self {
        let id: ElementId = id.into();
        let mut tmp = div()
            .id(id.clone())
            .h(px(crate::METRO_COMPACT_FORM_HEIGHT))
            .px(px(14.0))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(bg)
            .text_size(crate::ui_text_size(11.5))
            .text_color(fg)
            .cursor_pointer();
        Self {
            id,
            hover,
            focus,
            active: None,
            hover_text: None,
            tab_stop: true,
            tip: None,
            leading_icon: None,
            trailing_icon: None,
            style: tmp.style().clone(),
            children: Vec::new(),
            on_click: None,
            on_mouse_down: None,
        }
    }

    /// Compact preference-style primary action.
    pub fn primary(id: impl Into<ElementId>, ui: &UiTokens) -> Self {
        let colors = crate::MetroDesignColors::from_ui(ui);
        Self::new(
            id,
            to_hsla(colors.primary_bg),
            to_hsla(colors.primary_text),
            to_hsla(colors.primary_hover),
            to_hsla(colors.border_focus),
        )
        .border_0()
        .gap(px(7.0))
    }

    /// Compact preference-style secondary action.
    pub fn secondary(id: impl Into<ElementId>, ui: &UiTokens) -> Self {
        let colors = crate::MetroDesignColors::from_ui(ui);
        Self::new(
            id,
            to_hsla(ui.control_bg),
            to_hsla(ui.ink),
            to_hsla(ui.control_hover),
            to_hsla(colors.border_focus),
        )
        .border_1()
        .border_color(to_hsla(ui.control_line))
    }

    /// Compact preference-style destructive action; the caller still
    /// provides the confirmation and action.
    pub fn danger(id: impl Into<ElementId>, ui: &UiTokens) -> Self {
        let colors = crate::MetroDesignColors::from_ui(ui);
        Self::new(
            id,
            to_hsla(colors.danger_bg),
            to_hsla(colors.danger_text),
            to_hsla(colors.danger_hover),
            to_hsla(colors.border_focus),
        )
        .border_0()
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Icon painted before all children.
    pub fn leading_icon(mut self, icon: IconName, size: f32, color: Hsla) -> Self {
        self.leading_icon = Some((icon, size, color));
        self
    }

    /// Icon painted after all children.
    pub fn trailing_icon(mut self, icon: IconName, size: f32, color: Hsla) -> Self {
        self.trailing_icon = Some((icon, size, color));
        self
    }

    /// Delayed tooltip (the shared Metro tooltip); theme tokens
    /// are captured here because the tooltip paints from them.
    pub fn tooltip(mut self, tip: impl Into<SharedString>, ui: &UiTokens) -> Self {
        self.tip = Some((tip.into(), *ui));
        self
    }

    pub fn on_mouse_down(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down = Some((button, Rc::new(handler)));
        self
    }

    /// Text color applied under hover (fg stays as constructed otherwise).
    pub fn hover_text_color(mut self, color: Hsla) -> Self {
        self.hover_text = Some(color);
        self
    }

    /// Pressed-state background; defaults to the hover color.
    pub fn active_bg(mut self, color: Hsla) -> Self {
        self.active = Some(color);
        self
    }

    /// Whether keyboard Tab navigation stops on this button. Icon-only
    /// toolbar buttons migrated to `Button` pass `false` to preserve
    /// their previous non-tabbable behavior.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        // A keyed handle keeps Tab / Enter / Space activation and a11y focus
        // stable across re-renders, just like other native GPUI controls.
        let focus_handle = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone()
            .tab_index(0)
            .tab_stop(self.tab_stop);
        let mut el = div().id(self.id);
        *el.style() = self.style;
        if let Some((icon, size, color)) = self.leading_icon {
            el = el.child(create_icon(icon, size, color));
        }
        for child in self.children {
            el = el.child(child);
        }
        if let Some((icon, size, color)) = self.trailing_icon {
            el = el.child(create_icon(icon, size, color));
        }
        if let Some(handler) = self.on_click {
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        if let Some((button, handler)) = self.on_mouse_down {
            el = el.on_mouse_down(button, move |ev, window, cx| handler(ev, window, cx));
        }
        let hover = self.hover;
        let hover_text = self.hover_text;
        let focus = self.focus;
        let active = self.active.unwrap_or(hover);
        let el = el
            .role(gpui::accesskit::Role::Button)
            .track_focus(&focus_handle)
            .hover(move |style| {
                let style = style.bg(hover);
                match hover_text {
                    Some(color) => style.text_color(color),
                    None => style,
                }
            })
            .active(move |style| style.bg(active))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .on_any_mouse_down(|_, window, _| window.prevent_default());
        match self.tip {
            Some((tip, ui)) => with_tooltip(el, tip, &ui).into_any_element(),
            None => el.into_any_element(),
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{ColorRgba, MetroTheme, MetroThemeMode};

    fn luminance(c: ColorRgba) -> f64 {
        fn linear(v: u8) -> f64 {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(c.r) + 0.7152 * linear(c.b) + 0.0722 * linear(c.b)
    }
    fn contrast(a: ColorRgba, b: ColorRgba) -> f64 {
        let a = luminance(a);
        let b = luminance(b);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn dialog_variants_follow_each_metro_theme() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let colors = crate::MetroDesignColors::from_ui(&ui);
            let mut primary = Button::primary("primary", &ui);
            assert_eq!(
                primary.style().background,
                Some(to_hsla(colors.primary_bg).into())
            );
            assert_eq!(
                primary.style().text.color,
                Some(to_hsla(colors.primary_text))
            );
            assert_eq!(primary.hover, to_hsla(colors.primary_hover));
            let mut secondary = Button::secondary("secondary", &ui);
            assert_eq!(
                secondary.style().background,
                Some(to_hsla(ui.control_bg).into())
            );
            assert_eq!(secondary.style().text.color, Some(to_hsla(ui.ink)));
            assert_eq!(secondary.hover, to_hsla(ui.control_hover));
            let mut danger = Button::danger("danger", &ui);
            assert_eq!(
                danger.style().background,
                Some(to_hsla(colors.danger_bg).into())
            );
            assert_eq!(danger.style().text.color, Some(to_hsla(colors.danger_text)));
            assert_eq!(danger.hover, to_hsla(colors.danger_hover));
        }
    }

    #[test]
    fn dialog_actions_are_compact_sharp_and_danger_text_is_readable() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let mut danger = Button::danger("danger", &ui);
            assert_eq!(danger.style().size.height, Some(px(26.0).into()));
            assert!(danger.style().corner_radii.top_left.is_none());
            assert!(contrast(ui.danger_button_bg, ColorRgba::rgb(0xffffff)) >= 4.5);
            assert!(contrast(ColorRgba::rgb(0x9f253b), ColorRgba::rgb(0xffffff)) >= 4.5);
            assert!(contrast(ui.ink, ui.menu_bg) >= 4.5);
            assert!(contrast(ui.muted, ui.menu_bg) >= 4.5);
        }
    }
}
