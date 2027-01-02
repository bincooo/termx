//! Floating-dropdown binding and top-layer rendering for the main
//! menu bar.
//!
//! Same paradigm as the explorer context menus
//! (`panel::explorer_popup`): `MenuBarView` owns the open mirror
//! (for title highlighting), the recent list it feeds the menu from
//! and the row builders in `menu_v`; opening a title binds a
//! [`MenuDropdownBinding`] snapshot to the main window through the
//! cx window-handle registry, `MainView` stores it and mounts
//! [`dropdown_layer`] on its detached top layer, and the host
//! supplies the close handler that unbinds the binding and clears
//! the owner's mirror. Hover/submenu state lives in the binding and
//! is mutated through the host's weak entity; item clicks close
//! first, then dispatch back into `MenuBarView` as an event.

use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    Styled, TextRun, WeakEntity, Window, div,
};
use term_i18n::i18n;
use term_ui::menus::{
    MENU_BAR_GAP, MENU_BAR_LEFT, MENU_PANEL_BORDER, MENU_PANEL_PADDING, MENU_ROW_HEIGHT,
    MENU_SEPARATOR_HEIGHT, MenuClickHandler, MenuDropdown, MenuHoverHandler, MenuItem,
    MenuRowData, SubmenuPanel, menu_panel_height, menu_panel_height_at_scale,
};
use term_ui::primitives::IconName;
use term_ui::theme::to_hsla;

use super::MainView;
use super::menu_v::{MENU_LABEL_KEYS, MenuBarEvent, MenuBarView};
use super::panel::explorer_popup::FloatingMenuCloseHandler;

/// Gap between the bottom of the menu bar and the floating dropdown panel.
const DROPDOWN_TOP_GAP: f32 = 4.0;
/// Gap between a dropdown and the submenu panel opened beside it.
const SUBMENU_GAP: f32 = 2.0;
/// How far the submenu panel sits above its parent row, on top of the frame inset.
const SUBMENU_RAISE: f32 = 3.0;

/// Inline submenus a top-level dropdown row can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuSubmenu {
    OpenRecent,
}

/// One row of a dropdown panel before it is converted to `MenuRowData`.
#[derive(Clone)]
pub(crate) enum MenuRowSpec {
    Separator,
    Item {
        code: usize,
        icon: Option<IconName>,
        label: String,
        shortcut: &'static str,
        disabled: bool,
        checked: bool,
        submenu: Option<MenuSubmenu>,
    },
}

/// Measure one label with the given UI font and size so fixed widths can be
/// derived from the same shaping the bar renders with.
pub(super) fn text_width(window: &Window, text: &str, family: SharedString, size: f32) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: gpui::font(family),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(
                SharedString::from(text),
                term_ui::typography::ui_text_size(size),
                &[run],
                None,
            )
            .width(),
    )
}

/// Whether a row belongs to the Open Recent submenu. Hovering these rows keeps
/// the submenu open.
fn is_recent_submenu_row(code: usize) -> bool {
    // Recent rows and the clear row are built by `open_recent_specs` in
    // `menu_v` from these codes; keep the codes in sync there.
    code == super::menu_v::CLEAR_RECENT_CODE || code >= super::menu_v::RECENT_ITEM_CODE_BASE
}

/// Number of selectable rows and separators in a spec list, for panel sizing.
fn spec_counts(specs: &[MenuRowSpec]) -> (usize, usize) {
    let items = specs
        .iter()
        .filter(|spec| matches!(spec, MenuRowSpec::Item { .. }))
        .count();
    (items, specs.len() - items)
}

/// Convert specs to the rows a dropdown renders. Separators become `None`.
fn menu_rows(specs: Vec<MenuRowSpec>) -> Vec<Option<MenuRowData<usize, MenuSubmenu>>> {
    specs
        .into_iter()
        .map(|spec| match spec {
            MenuRowSpec::Separator => None,
            MenuRowSpec::Item {
                code,
                icon,
                label,
                shortcut,
                disabled,
                checked,
                submenu,
            } => Some(MenuRowData {
                item: MenuItem {
                    action: code,
                    label: label.clone(),
                    icon,
                    shortcut,
                    checked,
                    disabled,
                    submenu,
                },
                label: label.into(),
                raw: false,
            }),
        })
        .collect()
}

/// Panel width that fits its widest row: frame + row padding + icon column +
/// gaps (46px) around the shaped label and shortcut texts, with a 100px floor,
/// capped to the window.
fn measured_panel_width(
    window: &Window,
    specs: &[MenuRowSpec],
    family: &SharedString,
    win_w: f32,
) -> f32 {
    specs
        .iter()
        .filter_map(|spec| match spec {
            MenuRowSpec::Item {
                label, shortcut, ..
            } => Some((label.as_str(), *shortcut)),
            MenuRowSpec::Separator => None,
        })
        .map(|(label, shortcut)| {
            let label_w = text_width(window, label, family.clone(), 12.0);
            let shortcut_w = if shortcut.is_empty() {
                0.0
            } else {
                12.0 + text_width(window, shortcut, family.clone(), 11.0)
            };
            46.0 + label_w + shortcut_w
        })
        .fold(100.0_f32, f32::max)
        .ceil()
        .min((win_w - 8.0).max(1.0))
}

/// Snapshot of an open menu-bar dropdown, bound to the main window's
/// top layer: the rows its owner built plus the transient hover /
/// submenu state the layer mutates while it is up.
pub(crate) struct MenuDropdownBinding {
    menu: usize,
    specs: Vec<MenuRowSpec>,
    recent_specs: Vec<MenuRowSpec>,
    bar_height: f32,
    anim_seq: u64,
    hovered_row: Option<usize>,
    open_submenu: Option<MenuSubmenu>,
}

impl MenuDropdownBinding {
    pub(crate) fn new(
        menu: usize,
        specs: Vec<MenuRowSpec>,
        recent_specs: Vec<MenuRowSpec>,
        bar_height: f32,
        anim_seq: u64,
    ) -> Self {
        Self {
            menu,
            specs,
            recent_specs,
            bar_height,
            anim_seq,
            hovered_row: None,
            open_submenu: None,
        }
    }
}

/// Build the bound menu dropdown for the host window's top layer:
/// a full-window click-away backdrop with the anchored panel on top.
/// `chrome_height` is the client title bar height (0 with native
/// decorations) and `win_w`/`win_h` are the content-local window
/// size; all coordinates are content-local. Picking a row (or the
/// backdrop) calls `on_close` first, then the row's own dispatch.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dropdown_layer(
    binding: &MenuDropdownBinding,
    on_close: &FloatingMenuCloseHandler,
    main: &WeakEntity<MainView>,
    menu_bar: &WeakEntity<MenuBarView>,
    chrome_height: f32,
    win_w: f32,
    win_h: f32,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let ui = term_ui::theme::Theme::get(cx).ui;
    let family = MainView::ui_font_family(window);
    let menu = binding.menu;
    let top = chrome_height + binding.bar_height + DROPDOWN_TOP_GAP;

    let panel_width = measured_panel_width(window, &binding.specs, &family, win_w);
    let (item_count, separator_count) = spec_counts(&binding.specs);
    let height = menu_panel_height_at_scale(item_count, separator_count, window.scale_factor())
        .min((win_h - top - 4.0).max(80.0));

    // Anchor under the clicked title: left padding + preceding title
    // widths + gaps, clamped to stay inside the window.
    let title_widths: Vec<f32> = MENU_LABEL_KEYS
        .iter()
        .map(|key| (text_width(window, i18n(key), family.clone(), 11.5) + 16.0).ceil())
        .collect();
    let preceding: f32 = title_widths.get(..menu).map_or(0.0, |widths| widths.iter().sum());
    let left = (MENU_BAR_LEFT + preceding + menu as f32 * MENU_BAR_GAP)
        .clamp(4.0, (win_w - panel_width - 4.0).max(4.0));

    // The submenu is placed from the same geometry the rows use: the
    // first row starts after the padding and border, and each row and
    // separator adds its fixed height.
    let row_start = top + MENU_PANEL_PADDING + MENU_PANEL_BORDER;
    let mut row_y = row_start;
    let mut submenu_row_top = None;
    for spec in &binding.specs {
        match spec {
            MenuRowSpec::Separator => row_y += MENU_SEPARATOR_HEIGHT,
            MenuRowSpec::Item {
                submenu: Some(_), ..
            } => {
                submenu_row_top = Some(row_y);
                break;
            }
            MenuRowSpec::Item { .. } => row_y += MENU_ROW_HEIGHT,
        }
    }
    let submenu = match (binding.open_submenu, submenu_row_top) {
        (Some(MenuSubmenu::OpenRecent), Some(row_top)) => {
            let sub_width = measured_panel_width(window, &binding.recent_specs, &family, win_w);
            let (sub_items, sub_separators) = spec_counts(&binding.recent_specs);
            let sub_height = menu_panel_height(sub_items, sub_separators);
            // Open to the right of the dropdown, or to its left when there
            // is no room; keep the top inside the window.
            let right_left = left + panel_width + SUBMENU_GAP;
            let sub_left = if right_left + sub_width <= win_w - 4.0 {
                right_left
            } else {
                (left - SUBMENU_GAP - sub_width).max(4.0)
            };
            // The panel's first row starts inside its frame and padding, so
            // the outer edge goes that far above the parent row.
            let frame_inset = MENU_PANEL_PADDING + MENU_PANEL_BORDER;
            let sub_top = (row_top - frame_inset - SUBMENU_RAISE)
                .min((win_h - sub_height - 4.0).max(4.0));
            Some(Box::new(SubmenuPanel {
                rows: menu_rows(binding.recent_specs.clone()),
                top: sub_top,
                left: sub_left,
                width: sub_width,
            }))
        }
        _ => None,
    };

    let main_hover = main.clone();
    let on_hover: MenuHoverHandler<usize, MenuSubmenu> =
        Rc::new(move |code, submenu, _, _, entered, _, app| {
            let _ = main_hover.update(app, |main, mcx| {
                let Some(binding) = main.menu_layer.as_mut() else {
                    return;
                };
                let mut changed = false;
                if entered {
                    match submenu {
                        Some(open) if binding.open_submenu != Some(open) => {
                            binding.open_submenu = Some(open);
                            changed = true;
                        }
                        // Rows inside the submenu must not close it.
                        None if binding.open_submenu.is_some() && !is_recent_submenu_row(code) => {
                            binding.open_submenu = None;
                            changed = true;
                        }
                        _ => {}
                    }
                }
                let next = if entered {
                    Some(code)
                } else if binding.hovered_row == Some(code) {
                    None
                } else {
                    binding.hovered_row
                };
                if binding.hovered_row != next {
                    binding.hovered_row = next;
                    changed = true;
                }
                if changed {
                    mcx.notify();
                }
            });
        });
    let main_click = main.clone();
    let owner_click = menu_bar.clone();
    let close_click = on_close.clone();
    let on_click: MenuClickHandler<usize, MenuSubmenu> =
        Rc::new(move |code, submenu, _, _, _, app| {
            // A row that owns a submenu opens it and keeps the dropdown open.
            if let Some(open) = submenu {
                let _ = main_click.update(app, |main, mcx| {
                    if let Some(binding) = main.menu_layer.as_mut() {
                        binding.open_submenu = Some(open);
                    }
                    mcx.notify();
                });
                return;
            }
            close_click(app);
            let _ = owner_click.update(app, |_this, cx| {
                cx.emit(MenuBarEvent::MenuItemClicked(code));
                cx.notify();
            });
        });

    let dropdown = MenuDropdown {
        panel_id: "top-menu-dropdown",
        scroll_id: "top-menu-scroll",
        id_prefix: "top-menu-item",
        rows: menu_rows(binding.specs.clone()),
        top,
        left,
        width: panel_width,
        height,
        start_y: row_start,
        hovered: binding.hovered_row,
        open_submenu: binding.open_submenu,
        hover_bg: to_hsla(ui.menu_hover),
        mono_font: family,
        anim_seq: binding.anim_seq,
        on_hover,
        on_click,
        submenu,
    };

    let backdrop_left = on_close.clone();
    let backdrop_right = on_close.clone();
    let backdrop_middle = on_close.clone();
    div()
        .id("menu-dropdown-backdrop")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| backdrop_left(cx))
        .on_mouse_down(MouseButton::Right, move |_, _, cx| backdrop_right(cx))
        .on_mouse_down(
            MouseButton::Middle,
            move |_, _, cx| backdrop_middle(cx),
        )
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(dropdown)
        .into_any_element()
}
