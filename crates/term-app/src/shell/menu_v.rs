//! Main-window top menu bar and its floating dropdown.
//!
//! The bar itself is drawn by the snapshot component
//! [`term_ui::menus::MenuBar`]; this view owns the labels, measured widths,
//! bounds probes, open state, and right-side tool buttons. Clicking a menu
//! title opens its floating dropdown (rendered by the parent as a top layer
//! via [`MenuBarView::dropdown_layer`]); clicking the title again, another
//! title, a tool button, a menu item, or anywhere outside closes it.
//!
//! The Session, Window and Help menus have items so far. Session rows that
//! have no backend yet are clickable and do nothing. Open Recent is an inline
//! submenu that lists recently opened sessions. Item clicks are reported to
//! the parent as [`MenuBarEvent::MenuItemClicked`]; the parent routes
//! `ABOUT_CODE` to the About dialog window (`shell::dialog::about_v`) and
//! `CLEAR_RECENT_CODE` to the recent-session store.

use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, SharedString, Styled, TextRun, Window, div,
};
use term_i18n::{i18n, i18n_args};
use term_persist::RecentSession;
use term_theme::UiTokens;
use term_ui::menus::{
    MENU_BAR_GAP, MENU_BAR_LEFT, MENU_PANEL_BORDER, MENU_PANEL_PADDING, MENU_ROW_HEIGHT,
    MENU_SEPARATOR_HEIGHT, MenuBar, MenuBarEntry, MenuClickHandler, MenuDropdown, MenuHoverHandler,
    MenuItem, MenuRowData, MenuToolButton, SubmenuPanel, menu_panel_height,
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

/// Index of the Session menu in `MENU_LABEL_KEYS`.
const SESSION_MENU_INDEX: usize = 0;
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
/// Action codes for the Session rows. Rows without a backend are clickable
/// and do nothing yet.
const NEW_SESSION_CODE: usize = 10;
const DUPLICATE_SESSION_CODE: usize = 11;
const DISCONNECT_SESSION_CODE: usize = 12;
const RECONNECT_SESSION_CODE: usize = 13;
const OPEN_RECENT_CODE: usize = 14;
const SAVE_SESSION_AS_CODE: usize = 15;
const SAVE_SELECTION_AS_CODE: usize = 16;
const PROXY_CODE: usize = 17;
const LOG_CODE: usize = 18;
const PREFERENCES_CODE: usize = 19;
const CLOSE_VIEW_CODE: usize = 20;
const CLOSE_ALL_VIEWS_CODE: usize = 21;
const EXIT_CODE: usize = 22;
/// Clears the Open Recent list; handled by `MainView`.
pub(crate) const CLEAR_RECENT_CODE: usize = 23;
/// Open Recent rows: entry `n` of the list uses `RECENT_ITEM_CODE_BASE + n`.
const RECENT_ITEM_CODE_BASE: usize = 70;

/// Gap between the bottom of the menu bar and the floating dropdown panel.
const DROPDOWN_TOP_GAP: f32 = 4.0;
/// Gap between a dropdown and the submenu panel opened beside it.
const SUBMENU_GAP: f32 = 2.0;
/// How far the submenu panel sits above its parent row, on top of the frame inset.
const SUBMENU_RAISE: f32 = 3.0;

/// Inline submenus a top-level dropdown row can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuSubmenu {
    OpenRecent,
}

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
        submenu: Option<MenuSubmenu>,
    },
}

/// A row without a submenu.
fn item(
    code: usize,
    icon: Option<IconName>,
    label: String,
    shortcut: &'static str,
    disabled: bool,
) -> MenuRowSpec {
    MenuRowSpec::Item {
        code,
        icon,
        label,
        shortcut,
        disabled,
        submenu: None,
    }
}

/// Dropdown rows for a top-level menu index. Menus without items yet do not
/// open a panel.
fn menu_row_specs(menu: usize) -> Vec<MenuRowSpec> {
    match menu {
        SESSION_MENU_INDEX => vec![
            item(
                NEW_SESSION_CODE,
                Some(IconName::Plus),
                i18n("menu_bar.session_option.new_session").to_owned(),
                "Alt+N",
                false,
            ),
            item(
                DUPLICATE_SESSION_CODE,
                Some(IconName::Copy),
                i18n("menu_bar.session_option.duplicate_session").to_owned(),
                "",
                false,
            ),
            MenuRowSpec::Separator,
            item(
                DISCONNECT_SESSION_CODE,
                Some(IconName::Unplug),
                i18n("menu_bar.session_option.disconnect_session").to_owned(),
                "",
                false,
            ),
            item(
                RECONNECT_SESSION_CODE,
                Some(IconName::Refresh),
                i18n("menu_bar.session_option.reconnect_session").to_owned(),
                "",
                false,
            ),
            MenuRowSpec::Separator,
            MenuRowSpec::Item {
                code: OPEN_RECENT_CODE,
                icon: Some(IconName::History),
                label: i18n("menu_bar.session_option.open_recent").to_owned(),
                shortcut: "",
                disabled: false,
                submenu: Some(MenuSubmenu::OpenRecent),
            },
            MenuRowSpec::Separator,
            item(
                SAVE_SESSION_AS_CODE,
                Some(IconName::Save),
                i18n("menu_bar.session_option.save_session_as").to_owned(),
                "Ctrl+Shift+S",
                false,
            ),
            item(
                SAVE_SELECTION_AS_CODE,
                Some(IconName::Save),
                i18n("menu_bar.session_option.save_selection_as").to_owned(),
                "",
                false,
            ),
            MenuRowSpec::Separator,
            item(
                PROXY_CODE,
                Some(IconName::Proxy),
                i18n("menu_bar.session_option.proxy").to_owned(),
                "",
                false,
            ),
            item(
                LOG_CODE,
                Some(IconName::Log),
                i18n("menu_bar.session_option.log").to_owned(),
                "",
                false,
            ),
            item(
                PREFERENCES_CODE,
                Some(IconName::Settings),
                i18n("menu_bar.session_option.preferences").to_owned(),
                "",
                false,
            ),
            MenuRowSpec::Separator,
            item(
                CLOSE_VIEW_CODE,
                Some(IconName::Close),
                i18n("menu_bar.session_option.close_view").to_owned(),
                "Ctrl+Shift+W",
                false,
            ),
            item(
                CLOSE_ALL_VIEWS_CODE,
                None,
                i18n("menu_bar.session_option.close_all_views").to_owned(),
                "",
                false,
            ),
            MenuRowSpec::Separator,
            item(
                EXIT_CODE,
                None,
                i18n("menu_bar.session_option.exit").to_owned(),
                "Alt+F4",
                false,
            ),
        ],
        WINDOW_MENU_INDEX => vec![
            item(
                NEW_WINDOW_CODE,
                Some(IconName::Plus),
                i18n("menu_bar.window_option.new_window").to_owned(),
                "",
                false,
            ),
            item(
                RENAME_WINDOW_CODE,
                Some(IconName::Rename),
                i18n("menu_bar.window_option.rename_window").to_owned(),
                "",
                false,
            ),
            // Disabled while there is only one window (pictured state):
            // closing or switching away from it is not possible yet.
            item(
                CLOSE_WINDOW_CODE,
                Some(IconName::Close),
                i18n("menu_bar.window_option.close_window").to_owned(),
                "",
                true,
            ),
            MenuRowSpec::Separator,
            item(
                PREVIOUS_WINDOW_CODE,
                None,
                i18n("menu_bar.window_option.previous_window").to_owned(),
                "Ctrl+Shift+PgUp",
                true,
            ),
            item(
                NEXT_WINDOW_CODE,
                None,
                i18n("menu_bar.window_option.next_window").to_owned(),
                "Ctrl+Shift+PgDn",
                true,
            ),
            MenuRowSpec::Separator,
            item(
                WINDOW_ITEM_CODE,
                Some(IconName::List),
                i18n_args("menu_bar.window_option.window_item", &[("index", "1")]),
                "Ctrl+Shift+1",
                false,
            ),
        ],
        HELP_MENU_INDEX => vec![
            item(
                ABOUT_CODE,
                Some(IconName::Info),
                i18n("menu_bar.help_option.about").to_owned(),
                "",
                false,
            ),
            MenuRowSpec::Separator,
            item(
                VERSION_CODE,
                None,
                i18n_args(
                    "menu_bar.help_option.version",
                    &[("version", env!("CARGO_PKG_VERSION"))],
                ),
                "GPUI",
                true,
            ),
        ],
        _ => Vec::new(),
    }
}

/// Rows of the Open Recent submenu: one row per recent session, then the
/// clear action. The clear row is disabled while the list is empty.
fn open_recent_specs(recent: &[RecentSession]) -> Vec<MenuRowSpec> {
    let mut specs: Vec<MenuRowSpec> = recent
        .iter()
        .enumerate()
        .map(|(index, session)| {
            let icon = if session.transport == "ssh" {
                IconName::Server
            } else {
                IconName::Terminal
            };
            item(
                RECENT_ITEM_CODE_BASE + index,
                Some(icon),
                session.name.clone(),
                transport_shortcut(&session.transport),
                false,
            )
        })
        .collect();
    if !specs.is_empty() {
        specs.push(MenuRowSpec::Separator);
    }
    specs.push(item(
        CLEAR_RECENT_CODE,
        None,
        i18n("menu_bar.session_option.clear_recent_list").to_owned(),
        "",
        recent.is_empty(),
    ));
    specs
}

/// Transport label shown in the shortcut column of a recent-session row.
fn transport_shortcut(transport: &str) -> &'static str {
    match transport {
        "ssh" => "ssh",
        "tcp" => "tcp",
        "serial" => "serial",
        "telnet" => "telnet",
        _ => "local",
    }
}

/// Whether a row belongs to the Open Recent submenu. Hovering these rows keeps
/// the submenu open.
fn is_recent_submenu_row(code: usize) -> bool {
    code == CLEAR_RECENT_CODE || code >= RECENT_ITEM_CODE_BASE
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
                submenu,
            } => Some(MenuRowData {
                item: MenuItem {
                    action: code,
                    label: label.clone(),
                    icon,
                    shortcut,
                    checked: false,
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

/// Close the open dropdown, if any.
fn close_menu(host: &gpui::WeakEntity<MenuBarView>, app: &mut App) {
    let _ = host.update(app, |this, cx| {
        this.open_menu = None;
        this.hovered_row = None;
        this.open_submenu = None;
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
    /// Submenu opened from a dropdown row, if any.
    open_submenu: Option<MenuSubmenu>,
    /// Sessions listed under Session > Open Recent, newest first.
    recent: Vec<RecentSession>,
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
            open_submenu: None,
            recent: Vec::new(),
        }
    }

    /// Whether a dropdown panel is currently open.
    pub(super) fn is_open(&self) -> bool {
        self.open_menu.is_some()
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        self.hovered_row = None;
        self.open_submenu = None;
        cx.notify();
    }

    /// Replace the sessions listed under Session > Open Recent.
    pub fn set_recent(&mut self, recent: Vec<RecentSession>) {
        self.recent = recent;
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
        let menu = self.open_menu.unwrap_or(0);
        let top = chrome_height + self.height + DROPDOWN_TOP_GAP;

        let specs = menu_row_specs(menu);
        let panel_width = measured_panel_width(window, &specs, &family, win_w);
        let (item_count, separator_count) = spec_counts(&specs);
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
        for spec in &specs {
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
        let submenu = match (self.open_submenu, submenu_row_top) {
            (Some(MenuSubmenu::OpenRecent), Some(row_top)) => {
                let sub_specs = open_recent_specs(&self.recent);
                let sub_width = measured_panel_width(window, &sub_specs, &family, win_w);
                let (sub_items, sub_separators) = spec_counts(&sub_specs);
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
                    rows: menu_rows(sub_specs),
                    top: sub_top,
                    left: sub_left,
                    width: sub_width,
                }))
            }
            _ => None,
        };

        let host = cx.weak_entity();
        let on_hover: MenuHoverHandler<usize, MenuSubmenu> =
            Rc::new(move |code, submenu, _, _, entered, _, app| {
                let _ = host.update(app, |this, cx| {
                    let mut changed = false;
                    if entered {
                        match submenu {
                            Some(open) if this.open_submenu != Some(open) => {
                                this.open_submenu = Some(open);
                                changed = true;
                            }
                            // Rows inside the submenu must not close it.
                            None if this.open_submenu.is_some()
                                && !is_recent_submenu_row(code) =>
                            {
                                this.open_submenu = None;
                                changed = true;
                            }
                            _ => {}
                        }
                    }
                    let next = if entered {
                        Some(code)
                    } else if this.hovered_row == Some(code) {
                        None
                    } else {
                        this.hovered_row
                    };
                    if this.hovered_row != next {
                        this.hovered_row = next;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                });
            });
        let host = cx.weak_entity();
        let on_click: MenuClickHandler<usize, MenuSubmenu> =
            Rc::new(move |code, submenu, _, _, _, app| {
                let _ = host.update(app, |this, cx| {
                    // A row that owns a submenu opens it and keeps the dropdown open.
                    if let Some(open) = submenu {
                        this.open_submenu = Some(open);
                        cx.notify();
                        return;
                    }
                    this.open_menu = None;
                    this.hovered_row = None;
                    this.open_submenu = None;
                    cx.emit(MenuBarEvent::MenuItemClicked(code));
                    cx.notify();
                });
            });

        let dropdown = MenuDropdown {
            panel_id: "top-menu-dropdown",
            scroll_id: "top-menu-scroll",
            id_prefix: "top-menu-item",
            rows: menu_rows(specs),
            top,
            left,
            width: panel_width,
            height,
            start_y: row_start,
            hovered: self.hovered_row,
            open_submenu: self.open_submenu,
            hover_bg: to_hsla(ui.menu_hover),
            mono_font: family,
            anim_seq: self.anim_seq,
            on_hover,
            on_click,
            submenu,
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
                    this.open_submenu = None;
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
                    this.open_submenu = None;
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
