//! Main-window top menu bar and its floating dropdown.
//!
//! The bar itself is drawn by the snapshot component
//! [`term_ui::menus::MenuBar`]; this view owns the labels, measured widths,
//! bounds probes, open state, and right-side tool buttons. Clicking a menu
//! title opens its floating dropdown (rendered by the parent as a top layer
//! via [`MenuBarView::dropdown_layer`]); clicking the title again, another
//! title, a tool button, a menu item, or anywhere outside closes it.
//!
//! The Window and Help menus have items so far (Help: `About TermX...`
//! plus a disabled version row). Item clicks are reported to the parent as
//! [`MenuBarEvent::MenuItemClicked`]; the parent routes `ABOUT_CODE` to the
//! About dialog window (`shell::dialog::about_v`).

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, Styled, TextRun, Window, div,
};
use term_i18n::{i18n, i18n_args};
use term_theme::UiTokens;
use term_ui::menus::{
    MENU_BAR_GAP, MENU_BAR_LEFT, MENU_PANEL_BORDER, MENU_PANEL_PADDING, MenuBar, MenuBarEntry,
    MenuClickHandler, MenuDropdown, MenuHoverHandler, MenuItem, MenuRowData, MenuToolButton,
    menu_panel_height_at_scale,
};
use term_ui::primitives::IconName;
use term_ui::theme::to_hsla;

use super::MainView;

/// Top-level menu labels, left to right (`menu_bar.*` i18n keys).
const MENU_LABEL_KEYS: [&'static str; 6] = [
    "menu_bar.session",
    "menu_bar.view",
    "menu_bar.modes",
    "menu_bar.tools",
    "menu_bar.window",
    "menu_bar.help",
];

/// Index of the Window menu in `MENU_LABEL_KEYS`.
const WINDOW_MENU_INDEX: usize = 4;
/// Index of the Help menu in `MENU_LABEL_KEYS`.
const HELP_MENU_INDEX: usize = 5;
/// Action codes for the Window rows, reported via `MenuBarEvent::MenuItemClicked`.
const NEW_WINDOW_CODE: usize = 50;
const RENAME_WINDOW_CODE: usize = 51;
const CLOSE_WINDOW_CODE: usize = 52;
const PREVIOUS_WINDOW_CODE: usize = 53;
const NEXT_WINDOW_CODE: usize = 54;
const WINDOW_ITEM_CODE: usize = 55;
/// Action codes for the Help rows, reported via `MenuBarEvent::MenuItemClicked`.
/// `ABOUT_CODE` is consumed by `MainView` to open the About dialog window.
pub(crate) const ABOUT_CODE: usize = 60;
const VERSION_CODE: usize = 61;

/// Gap between the bottom of the menu bar and the floating dropdown panel.
const DROPDOWN_TOP_GAP: f32 = 4.0;

/// Right-side tool buttons on the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuBarTool {
    Search,
    Tunnels,
    FocusMode,
}

/// Events emitted by the menu bar to its parent. Titles and tools are handled
/// inside the view (open/close state); item clicks are routed by the parent
/// subscription in `MainView` (currently the About dialog).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuBarEvent {
    /// A top-level menu title was clicked (index into `MENU_LABEL_KEYS`).
    MenuClicked(usize),
    /// A right-side tool button was clicked.
    ToolClicked(MenuBarTool),
    /// A dropdown item was clicked (menu item action code).
    MenuItemClicked(usize),
}

impl EventEmitter<MenuBarEvent> for MenuBarView {}

/// Measure one label with the given UI font and size so fixed widths can be
/// derived from the same shaping the bar renders with.
fn text_width(window: &Window, text: &str, family: SharedString, size: f32) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: gpui::font(family),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window.text_system().shape_line(
            SharedString::from(text),
            term_ui::typography::ui_text_size(size),
            &[run],
            None,
        )
        .width(),
    )
}

/// Build one right-side tool button: borderless, full bar height, transparent
/// at rest with hover/active fills. `label_key = None` renders icon-only.
fn tool_button(
    id: &'static str,
    icon: IconName,
    label_key: Option<&'static str>,
    tooltip_key: &'static str,
    ui: UiTokens,
) -> MenuToolButton {
    MenuToolButton {
        id,
        icon,
        label: label_key.map(|key| i18n(key).into()),
        tooltip: i18n(tooltip_key).into(),
        bg: gpui::transparent_black(),
        ink: to_hsla(ui.menu_item_ink),
        label_ink: ui.menu_item_ink,
        hover_bg: to_hsla(ui.hover),
        hover_ink: Some(to_hsla(ui.ink)),
        active_bg: to_hsla(ui.active),
        icon_only: label_key.is_none(),
    }
}

/// One row of a dropdown panel before it is converted to `MenuRowData`.
enum MenuRowSpec {
    Separator,
    Item {
        code: usize,
        icon: Option<IconName>,
        label: String,
        shortcut: &'static str,
        disabled: bool,
    },
}

/// Dropdown rows for a top-level menu index. Menus other than Window and
/// Help have no items yet, so their titles do not open a panel.
fn menu_row_specs(menu: usize) -> Vec<MenuRowSpec> {
    match menu {
        WINDOW_MENU_INDEX => vec![
            MenuRowSpec::Item {
                code: NEW_WINDOW_CODE,
                icon: Some(IconName::Plus),
                label: i18n("menu_bar.window_option.new_window").to_owned(),
                shortcut: "",
                disabled: false,
            },
            MenuRowSpec::Item {
                code: RENAME_WINDOW_CODE,
                icon: Some(IconName::Rename),
                label: i18n("menu_bar.window_option.rename_window").to_owned(),
                shortcut: "",
                disabled: false,
            },
            // Disabled while there is only one window (pictured state):
            // closing or switching away from it is not possible yet.
            MenuRowSpec::Item {
                code: CLOSE_WINDOW_CODE,
                icon: Some(IconName::Close),
                label: i18n("menu_bar.window_option.close_window").to_owned(),
                shortcut: "",
                disabled: true,
            },
            MenuRowSpec::Separator,
            MenuRowSpec::Item {
                code: PREVIOUS_WINDOW_CODE,
                icon: None,
                label: i18n("menu_bar.window_option.previous_window").to_owned(),
                shortcut: "Ctrl+Shift+PgUp",
                disabled: true,
            },
            MenuRowSpec::Item {
                code: NEXT_WINDOW_CODE,
                icon: None,
                label: i18n("menu_bar.window_option.next_window").to_owned(),
                shortcut: "Ctrl+Shift+PgDn",
                disabled: true,
            },
            MenuRowSpec::Separator,
            MenuRowSpec::Item {
                code: WINDOW_ITEM_CODE,
                icon: Some(IconName::List),
                label: i18n_args("menu_bar.window_option.window_item", &[("index", "1")]),
                shortcut: "Ctrl+Shift+1",
                disabled: false,
            },
        ],
        HELP_MENU_INDEX => vec![
            MenuRowSpec::Item {
                code: ABOUT_CODE,
                icon: Some(IconName::Info),
                label: i18n("menu_bar.help_option.about").to_owned(),
                shortcut: "",
                disabled: false,
            },
            MenuRowSpec::Separator,
            MenuRowSpec::Item {
                code: VERSION_CODE,
                icon: None,
                label: i18n_args(
                    "menu_bar.help_option.version",
                    &[("version", env!("CARGO_PKG_VERSION"))],
                ),
                shortcut: "GPUI",
                disabled: true,
            },
        ],
        _ => Vec::new(),
    }
}

/// Close the open dropdown, if any.
fn close_menu(host: &gpui::WeakEntity<MenuBarView>, app: &mut App) {
    let _ = host.update(app, |this, cx| {
        this.open_menu = None;
        this.hovered_row = None;
        cx.notify();
    });
}

/// Mouse-down handler for the click-away backdrop behind the dropdown.
fn backdrop_close_handler(
    host: gpui::WeakEntity<MenuBarView>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, _, app| close_menu(&host, app)
}

/// Custom top menu bar below the window title bar, plus its dropdown state.
pub struct MenuBarView {
    height: f32,
    /// Per-menu bounds probes reported by the rendered titles. Retained for
    /// future native popup anchoring; the in-window panel anchors by the
    /// computed title widths instead.
    menu_bounds: Vec<Rc<Cell<Option<Bounds<Pixels>>>>>,
    /// Index of the currently open dropdown, if any.
    open_menu: Option<usize>,
    /// Action code of the dropdown row under the pointer, if any.
    hovered_row: Option<usize>,
    /// Bumped whenever the dropdown (re)opens, to replay its fade-in.
    anim_seq: u64,
}

impl MenuBarView {
    pub fn new(height: f32) -> Self {
        Self {
            height,
            menu_bounds: MENU_LABEL_KEYS
                .iter()
                .map(|_| Rc::new(Cell::new(None::<Bounds<Pixels>>)))
                .collect(),
            open_menu: None,
            hovered_row: None,
            anim_seq: 0,
        }
    }

    /// Whether a dropdown panel is currently open.
    pub(super) fn is_open(&self) -> bool {
        self.open_menu.is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.hovered_row = None;
        cx.notify();
    }

    /// Floating dropdown layer for the open menu: a full-window click-away
    /// backdrop with the anchored panel on top. The parent mounts this as a
    /// top layer (after the body) so the panel paints over the workspace.
    /// `chrome_height` is the client title bar height (0 with native
    /// decorations) and `win_w`/`win_h` are the content-local window size;
    /// all coordinates are content-local.
    pub(super) fn dropdown_layer(
        &self,
        chrome_height: f32,
        win_w: f32,
        win_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = term_ui::theme::Theme::get(cx).ui;
        let family = MainView::ui_font_family(window);
        let mono_font = family.clone();
        let menu = self.open_menu.unwrap_or(0);
        let top = chrome_height + self.height + DROPDOWN_TOP_GAP;

        let specs = menu_row_specs(menu);
        // Panel width follows the widest row: frame + row padding + icon
        // column + gaps (46px) around the shaped label and shortcut texts,
        // with a 100px floor as before.
        let panel_width = specs
            .iter()
            .filter_map(|spec| match spec {
                MenuRowSpec::Item {
                    label, shortcut, ..
                } => Some((label, *shortcut)),
                MenuRowSpec::Separator => None,
            })
            .map(|(label, shortcut)| {
                let label_w = text_width(window, label, family.clone(), 12.0);
                let shortcut_w = if shortcut.is_empty() {
                    0.0
                } else {
                    12.0 + text_width(window, shortcut, mono_font.clone(), 11.0)
                };
                46.0 + label_w + shortcut_w
            })
            .fold(100.0_f32, f32::max)
            .ceil()
            .min((win_w - 8.0).max(1.0));
        let item_count = specs
            .iter()
            .filter(|spec| matches!(spec, MenuRowSpec::Item { .. }))
            .count();
        let separator_count = specs
            .iter()
            .filter(|spec| matches!(spec, MenuRowSpec::Separator))
            .count();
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

        let rows: Vec<Option<MenuRowData<usize, ()>>> = specs
            .into_iter()
            .map(|spec| match spec {
                MenuRowSpec::Separator => None,
                MenuRowSpec::Item {
                    code,
                    icon,
                    label,
                    shortcut,
                    disabled,
                } => Some(MenuRowData {
                    item: MenuItem {
                        action: code,
                        label: label.clone(),
                        icon,
                        shortcut,
                        checked: false,
                        disabled,
                        submenu: None,
                    },
                    label: label.into(),
                    raw: false,
                }),
            })
            .collect();

        let host = cx.weak_entity();
        let on_hover: MenuHoverHandler<usize, ()> = Rc::new(move |code, _, _, _, entered, _, app| {
            let _ = host.update(app, |this, cx| {
                let next = if entered {
                    Some(code)
                } else if this.hovered_row == Some(code) {
                    None
                } else {
                    this.hovered_row
                };
                if this.hovered_row != next {
                    this.hovered_row = next;
                    cx.notify();
                }
            });
        });
        let host = cx.weak_entity();
        let on_click: MenuClickHandler<usize, ()> =
            Rc::new(move |code, _, _, _, _, app| {
                let _ = host.update(app, |this, cx| {
                    this.open_menu = None;
                    this.hovered_row = None;
                    cx.emit(MenuBarEvent::MenuItemClicked(code));
                    cx.notify();
                });
            });

        let dropdown = MenuDropdown {
            panel_id: "top-menu-dropdown",
            scroll_id: "top-menu-scroll",
            id_prefix: "top-menu-item",
            rows,
            top,
            left,
            width: panel_width,
            height,
            start_y: top + MENU_PANEL_PADDING + MENU_PANEL_BORDER,
            hovered: self.hovered_row,
            open_submenu: None,
            hover_bg: to_hsla(ui.menu_hover),
            mono_font,
            anim_seq: self.anim_seq,
            on_hover,
            on_click,
            submenu: None,
        };

        div()
            .id("menu-dropdown-backdrop")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .cursor_default()
            .on_mouse_down(MouseButton::Left, backdrop_close_handler(cx.weak_entity()))
            .on_mouse_down(MouseButton::Right, backdrop_close_handler(cx.weak_entity()))
            .on_mouse_down(MouseButton::Middle, backdrop_close_handler(cx.weak_entity()))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(dropdown)
            .into_any_element()
    }
}

impl Render for MenuBarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = term_ui::theme::Theme::get(cx).ui;
        let family = MainView::ui_font_family(window);

        let menus = MENU_LABEL_KEYS
            .iter()
            .copied()
            .enumerate()
            .map(|(idx, key)| {
                let label = i18n(key);
                MenuBarEntry {
                    label: label.into(),
                    tooltip: i18n_args("menu_bar.menu_tip", &[("menu", label)]).into(),
                    width: (text_width(window, label, family.clone(), 11.5) + 16.0).ceil(),
                    is_open: self.open_menu == Some(idx),
                    bounds: self.menu_bounds[idx].clone(),
                }
            })
            .collect();

        let host = cx.weak_entity();
        let on_menu_click: Rc<dyn Fn(usize, &mut Window, &mut App)> =
            Rc::new(move |idx, _window, app| {
                let _ = host.update(app, |this, cx| {
                    // Titles open and switch only on click; a title with no
                    // items yet (or the open one) closes instead.
                    let no_items = menu_row_specs(idx).is_empty();
                    this.open_menu = if this.open_menu == Some(idx) || no_items {
                        None
                    } else {
                        Some(idx)
                    };
                    this.hovered_row = None;
                    this.anim_seq = this.anim_seq.wrapping_add(1);
                    cx.emit(MenuBarEvent::MenuClicked(idx));
                    cx.notify();
                });
            });
        let host = cx.weak_entity();
        let on_tool_click: Rc<dyn Fn(&'static str, &mut Window, &mut App)> =
            Rc::new(move |id, _window, app| {
                let tool = match id {
                    "menu-tool-search" => MenuBarTool::Search,
                    "menu-tool-tunnels" => MenuBarTool::Tunnels,
                    "menu-tool-focus" => MenuBarTool::FocusMode,
                    _ => return,
                };
                let _ = host.update(app, |this, cx| {
                    this.open_menu = None;
                    this.hovered_row = None;
                    cx.emit(MenuBarEvent::ToolClicked(tool));
                    cx.notify();
                });
            });

        MenuBar {
            menus,
            tools: vec![
                tool_button(
                    "menu-tool-search",
                    IconName::Search,
                    None,
                    "menu_bar.search_tip",
                    ui,
                ),
                tool_button(
                    "menu-tool-tunnels",
                    IconName::Tunnel,
                    Some("menu_bar.tunnels"),
                    "menu_bar.tunnels_tip",
                    ui,
                ),
                tool_button(
                    "menu-tool-focus",
                    IconName::Focus,
                    Some("menu_bar.focus_mode"),
                    "menu_bar.focus_mode_tip",
                    ui,
                ),
            ],
            height: self.height,
            on_menu_click,
            on_tool_click,
            on_tool_right_click: None,
        }
    }
}
