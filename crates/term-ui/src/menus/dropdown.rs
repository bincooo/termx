//! Top-menu dropdown shells: a bare row list ([`MenuEntries`]) and the
//! positioned, animated dropdown panel ([`MenuDropdown`]) with an optional
//! inline submenu. Hover/click semantics (submenu opening, native popup
//! deferral, command execution) stay with the host through the callbacks;
//! the callbacks receive the row's measured bounds and accumulated top so
//! the host can anchor submenus exactly as before.
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, App, Bounds, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement,
    Pixels, RenderOnce, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    canvas, div, px,
};

use super::{
    MENU_PANEL_BORDER, MENU_PANEL_PADDING, MENU_ROW_HEIGHT, MENU_SEPARATOR_HEIGHT, MenuItem,
    floating_menu_shadows, menu_panel,
    menu_scroll_content, menu_separator,
};

/// A menu row with its display label already resolved by the host
/// (translation and raw-label ranges stay host-side).
pub struct MenuRowData<A, S> {
    pub item: MenuItem<A, S>,
    pub label: SharedString,
    pub raw: bool,
}

pub type MenuHoverHandler<A, S> =
    Rc<dyn Fn(A, Option<S>, f32, Option<Bounds<Pixels>>, bool, &mut Window, &mut App)>;
pub type MenuClickHandler<A, S> =
    Rc<dyn Fn(A, Option<S>, f32, Option<Bounds<Pixels>>, &mut Window, &mut App)>;

#[allow(clippy::too_many_arguments)]
fn menu_row_element<A, S>(
    data: &MenuRowData<A, S>,
    id_prefix: &'static str,
    row_top_y: f32,
    hovered: Option<A>,
    open_submenu: Option<S>,
    hover_bg: Hsla,
    mono_font: SharedString,
    on_hover: &MenuHoverHandler<A, S>,
    on_click: &MenuClickHandler<A, S>,
    cx: &App,
) -> Stateful<gpui::Div>
where
    A: Copy + PartialEq + Into<usize> + 'static,
    S: Copy + PartialEq + 'static,
{
    let code = data.item.action;
    let submenu = data.item.submenu;
    let disabled = data.item.disabled;
    let is_hovered = !disabled
        && (hovered == Some(code) || (submenu.is_some() && open_submenu == submenu));
    // Measure the actual row rather than accumulating layout guesses:
    // borders, scale factors and separators can otherwise shift the child menu.
    let row_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let bounds_probe = row_bounds.clone();
    let hover_bounds = row_bounds.clone();
    let hover_cb = on_hover.clone();
    let click_cb = on_click.clone();

    data.item
        .draw(
            (id_prefix, code.into()),
            &data.label,
            data.raw,
            is_hovered,
            hover_bg,
            mono_font,
            cx,
        )
        .child(
            canvas(
                move |bounds, _, _| bounds_probe.set(Some(bounds)),
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .when(!disabled, move |el| {
            el.on_hover(move |entered, window, cx| {
                hover_cb(code, submenu, row_top_y, hover_bounds.get(), *entered, window, cx);
            })
            .on_click(move |_, window, cx| {
                click_cb(code, submenu, row_top_y, row_bounds.get(), window, cx);
            })
        })
}

/// Bare menu row list (no panel). `start_y` is the accumulated Y of the
/// first row, used as the submenu anchor fallback.
#[derive(gpui::IntoElement)]
pub struct MenuEntries<A, S>
where
    A: Copy + PartialEq + Into<usize> + 'static,
    S: Copy + PartialEq + 'static,
{
    pub rows: Vec<Option<MenuRowData<A, S>>>,
    pub id_prefix: &'static str,
    pub start_y: f32,
    pub hovered: Option<A>,
    pub open_submenu: Option<S>,
    pub hover_bg: Hsla,
    pub mono_font: SharedString,
    pub on_hover: MenuHoverHandler<A, S>,
    pub on_click: MenuClickHandler<A, S>,
}

impl<A, S> RenderOnce for MenuEntries<A, S>
where
    A: Copy + PartialEq + Into<usize> + 'static,
    S: Copy + PartialEq + 'static,
{
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let MenuEntries {
            rows,
            id_prefix,
            start_y,
            hovered,
            open_submenu,
            hover_bg,
            mono_font,
            on_hover,
            on_click,
        } = self;
        let mut y = start_y;
        div().children(rows.iter().map(|row| match row {
            None => {
                y += MENU_SEPARATOR_HEIGHT;
                menu_separator(cx).into_any_element()
            }
            Some(data) => {
                let top = y;
                y += MENU_ROW_HEIGHT;
                menu_row_element(
                    data,
                    id_prefix,
                    top,
                    hovered,
                    open_submenu,
                    hover_bg,
                    mono_font.clone(),
                    &on_hover,
                    &on_click,
                    cx,
                )
                .into_any_element()
            }
        }))
    }
}

/// Inline submenu panel data (position precomputed by the host).
pub struct SubmenuPanel<A, S> {
    pub rows: Vec<Option<MenuRowData<A, S>>>,
    pub top: f32,
    pub left: f32,
    pub width: f32,
}

/// Positioned, animated top-menu dropdown with an optional inline submenu.
#[derive(gpui::IntoElement)]
pub struct MenuDropdown<A, S>
where
    A: Copy + PartialEq + Into<usize> + 'static,
    S: Copy + PartialEq + 'static,
{
    pub panel_id: &'static str,
    pub scroll_id: &'static str,
    pub id_prefix: &'static str,
    pub rows: Vec<Option<MenuRowData<A, S>>>,
    pub top: f32,
    pub left: f32,
    pub width: f32,
    pub height: f32,
    pub start_y: f32,
    pub hovered: Option<A>,
    pub open_submenu: Option<S>,
    pub hover_bg: Hsla,
    pub mono_font: SharedString,
    pub anim_seq: u64,
    pub on_hover: MenuHoverHandler<A, S>,
    pub on_click: MenuClickHandler<A, S>,
    pub submenu: Option<Box<SubmenuPanel<A, S>>>,
}

impl<A, S> RenderOnce for MenuDropdown<A, S>
where
    A: Copy + PartialEq + Into<usize> + 'static,
    S: Copy + PartialEq + 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let MenuDropdown {
            panel_id,
            scroll_id,
            id_prefix,
            rows,
            top,
            left,
            width,
            height,
            start_y,
            hovered,
            open_submenu,
            hover_bg,
            mono_font,
            anim_seq,
            on_hover,
            on_click,
            submenu,
        } = self;

        let entries = MenuEntries {
            rows,
            id_prefix,
            start_y,
            hovered,
            open_submenu,
            hover_bg,
            mono_font: mono_font.clone(),
            on_hover: on_hover.clone(),
            on_click: on_click.clone(),
        };
        let main_panel = menu_panel(panel_id, cx)
            .occlude()
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(width))
            .shadow(floating_menu_shadows(cx))
            .h(px(height))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_scroll_content(scroll_id).child(RenderOnce::render(entries, window, cx)))
            .with_animation(
                ("top-menu-anim", anim_seq),
                Animation::new(Duration::from_millis(120))
                    .with_easing(|t| 1.0 - (1.0 - t).powi(4)),
                move |el, delta| el.opacity(0.25 + 0.75 * delta),
            );

        let mut wrap = div()
            .id("top-menu-layer-wrap")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(main_panel);

        if let Some(sub) = submenu {
            let sub_entries = MenuEntries {
                rows: sub.rows,
                id_prefix: "top-submenu-item",
                // `sub.top` is the panel's outer edge; rows sit inside its frame
                // and padding, exactly as the main panel's rows do.
                start_y: sub.top + MENU_PANEL_PADDING + MENU_PANEL_BORDER,
                hovered,
                open_submenu,
                hover_bg,
                mono_font,
                on_hover,
                on_click,
            };
            let sub_panel = menu_panel("top-submenu-dropdown", cx)
                .occlude()
                .absolute()
                .top(px(sub.top))
                .left(px(sub.left))
                .w(px(sub.width))
                .shadow(floating_menu_shadows(cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .child(RenderOnce::render(sub_entries, window, cx));
            wrap = wrap.child(sub_panel);
        }
        wrap
    }
}
