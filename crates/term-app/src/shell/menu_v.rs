//! Main-window top menu bar and its floating dropdown.
//!
//! The bar itself is drawn by the snapshot component
//! [`term_ui::menus::MenuBar`]; this view owns the labels, measured widths,
//! bounds probes, open state, and right-side tool buttons. Clicking a menu
//! title binds its dropdown snapshot to the main window's top layer
//! (see `menu_popup`); clicking the title again, another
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
    App, Bounds, Context, EventEmitter, IntoElement, Pixels, Render, Window,
};
use term_i18n::{i18n, i18n_args};
use term_persist::RecentSession;
use term_theme::{ThemeMode, UiTokens};
use term_ui::menus::{MenuBar, MenuBarEntry, MenuToolButton};
use term_ui::modal::WindowHandleRegistry;
use term_ui::primitives::IconName;
use term_ui::theme::to_hsla;

use super::menu_popup::{MenuDropdownBinding, MenuRowSpec, MenuSubmenu, text_width};
use super::{MAIN_WINDOW_KEY, MainView};

/// Top-level menu labels, left to right (`menu_bar.*` i18n keys).
pub(super) const MENU_LABEL_KEYS: [&'static str; 5] = [
    "menu_bar.session",
    "menu_bar.view",
    "menu_bar.tools",
    "menu_bar.window",
    "menu_bar.help",
];

/// Index of the Session menu in `MENU_LABEL_KEYS`.
const SESSION_MENU_INDEX: usize = 0;
/// Index of the Window menu in `MENU_LABEL_KEYS`.
const WINDOW_MENU_INDEX: usize = 3;
/// Index of the Help menu in `MENU_LABEL_KEYS`.
const HELP_MENU_INDEX: usize = 4;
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
pub(crate) const RECENT_ITEM_CODE_BASE: usize = 70;
/// Appearance rows in the Window menu, reported via `MenuBarEvent` and
/// routed by `MainView` (theme mode, terminal colour scheme, bold text,
/// keyword highlighting).
pub(crate) const THEME_DARK_CODE: usize = 24;
pub(crate) const THEME_LIGHT_CODE: usize = 25;
pub(crate) const THEME_GOLD_CODE: usize = 26;
pub(crate) const BOLD_TEXT_CODE: usize = 27;
pub(crate) const HIGHLIGHT_KEYWORDS_CODE: usize = 28;
/// Custom terminal scheme rows: entry `n` (0 = built-in default, then the
/// scanned `.itermcolors` choices) uses `SCHEME_ITEM_CODE_BASE + n`.
pub(crate) const SCHEME_ITEM_CODE_BASE: usize = 80;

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
        checked: false,
        submenu: None,
    }
}

/// A row without a submenu, with an explicit checkmark state.
fn checked_item(
    code: usize,
    icon: Option<IconName>,
    label: String,
    shortcut: &'static str,
    disabled: bool,
    checked: bool,
) -> MenuRowSpec {
    MenuRowSpec::Item {
        code,
        icon,
        label,
        shortcut,
        disabled,
        checked,
        submenu: None,
    }
}

/// Dropdown rows for a top-level menu index. Menus without items yet do not
/// open a panel.
fn menu_row_specs(
    menu: usize,
    appearance: &TerminalAppearanceState,
) -> Vec<MenuRowSpec> {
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
                checked: false,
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
        WINDOW_MENU_INDEX => {
            let mut rows = vec![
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
            ];
            // Appearance, mirroring the gpui branch's terminal colour
            // settings: theme mode, custom `.itermcolors` scheme, bold text.
            rows.push(MenuRowSpec::Separator);
            let mode = appearance.theme_mode;
            rows.push(checked_item(
                THEME_DARK_CODE,
                Some(IconName::Moon),
                i18n("theme.dark").to_owned(),
                "",
                false,
                mode == ThemeMode::Dark,
            ));
            rows.push(checked_item(
                THEME_LIGHT_CODE,
                Some(IconName::Sun),
                i18n("theme.light").to_owned(),
                "",
                false,
                mode == ThemeMode::Light,
            ));
            rows.push(checked_item(
                THEME_GOLD_CODE,
                Some(IconName::Crown),
                i18n("theme.gold").to_owned(),
                "",
                false,
                mode == ThemeMode::Gold,
            ));
            rows.push(MenuRowSpec::Separator);
            rows.push(checked_item(
                SCHEME_ITEM_CODE_BASE,
                Some(IconName::Terminal),
                i18n("menu_bar.window_option.terminal_scheme_default").to_owned(),
                "",
                false,
                appearance.current_scheme_path.is_empty(),
            ));
            for (index, choice) in appearance.schemes.iter().enumerate() {
                let selected = !appearance.current_scheme_path.is_empty()
                    && appearance.current_scheme_path == choice.path;
                rows.push(checked_item(
                    SCHEME_ITEM_CODE_BASE + 1 + index,
                    Some(IconName::Terminal),
                    choice.label.clone(),
                    "",
                    !choice.available,
                    selected,
                ));
            }
            rows.push(MenuRowSpec::Separator);
            rows.push(checked_item(
                BOLD_TEXT_CODE,
                None,
                i18n("menu_bar.window_option.bold_text").to_owned(),
                "",
                false,
                appearance.bold_text,
            ));
            rows.push(checked_item(
                HIGHLIGHT_KEYWORDS_CODE,
                None,
                i18n("menu_bar.window_option.highlight_keywords").to_owned(),
                "",
                false,
                appearance.highlight_keywords,
            ));
            rows
        }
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

/// One selectable custom terminal colour scheme (`.itermcolors` file)
/// shown in the Window menu. `available` is false when the file cannot be
/// parsed; such rows render disabled.
#[derive(Clone)]
pub(crate) struct TerminalSchemeChoice {
    pub path: String,
    pub label: String,
    pub available: bool,
}

/// Appearance state mirrored into the Window menu checkmarks: theme mode,
/// custom terminal schemes, and the bold-text toggle.
#[derive(Clone, Default)]
pub(crate) struct TerminalAppearanceState {
    pub theme_mode: ThemeMode,
    pub schemes: Vec<TerminalSchemeChoice>,
    /// Selected scheme path; empty means the built-in scheme for the mode.
    pub current_scheme_path: String,
    pub bold_text: bool,
    pub highlight_keywords: bool,
}

/// Custom top menu bar below the window title bar, plus its dropdown state.
pub struct MenuBarView {
    height: f32,
    /// Per-menu bounds probes reported by the rendered titles. Retained for
    /// future native popup anchoring; the in-window panel anchors by the
    /// computed title widths instead.
    menu_bounds: Vec<Rc<Cell<Option<Bounds<Pixels>>>>>,
    /// Index of the currently open dropdown, if any. Mirror of the
    /// binding stored by `MainView`, kept for title highlighting;
    /// hover/submenu state lives in the binding (`menu_popup`).
    open_menu: Option<usize>,
    /// Bumped whenever the dropdown (re)opens, to replay its fade-in.
    anim_seq: u64,
    /// Sessions listed under Session > Open Recent, newest first.
    recent: Vec<RecentSession>,
    /// Appearance state mirrored into the Window menu checkmarks, pushed
    /// by `MainView` whenever theme mode, scheme or bold text changes.
    appearance: TerminalAppearanceState,
}

/// Bind a menu dropdown snapshot to the main window's top layer through
/// the cx registry (see `menu_popup`). Deferred: a window cannot be
/// re-entered during click dispatch.
fn defer_bind_menu(cx: &mut App, binding: MenuDropdownBinding) {
    let Some(handle) = WindowHandleRegistry::handle_for(cx, MAIN_WINDOW_KEY)
        .and_then(|handle| handle.downcast::<MainView>())
    else {
        log::warn!("Menu dropdown: no main window registered under {MAIN_WINDOW_KEY:?}");
        return;
    };
    cx.defer(move |cx| {
        if let Err(error) = handle.update(cx, |main, _window, main_cx| {
            main.bind_menu_layer(binding, main_cx);
        }) {
            log::warn!("Could not bind menu dropdown to the main window: {error}");
        }
    });
}

/// Unbind the menu dropdown from the main window's top layer.
fn defer_unbind_menu(cx: &mut App) {
    let Some(handle) = WindowHandleRegistry::handle_for(cx, MAIN_WINDOW_KEY)
        .and_then(|handle| handle.downcast::<MainView>())
    else {
        return;
    };
    cx.defer(move |cx| {
        let _ = handle.update(cx, |main, _window, main_cx| {
            main.unbind_menu_layer(main_cx);
        });
    });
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
            anim_seq: 0,
            recent: Vec::new(),
            appearance: TerminalAppearanceState::default(),
        }
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        self.open_menu = None;
        cx.notify();
    }

    /// Replace the sessions listed under Session > Open Recent.
    pub fn set_recent(&mut self, recent: Vec<RecentSession>) {
        self.recent = recent;
    }

    /// Replace the appearance state mirrored into the Window menu rows
    /// (theme mode, custom terminal schemes, bold text).
    pub(crate) fn set_terminal_appearance(&mut self, appearance: TerminalAppearanceState) {
        self.appearance = appearance;
    }

    /// Snapshot this menu (its rows plus the Open Recent rows) as the
    /// binding `MainView` mounts on the top layer (see `menu_popup`).
    fn dropdown_binding(&self, menu: usize) -> MenuDropdownBinding {
        MenuDropdownBinding::new(
            menu,
            menu_row_specs(menu, &self.appearance),
            open_recent_specs(&self.recent),
            self.height,
            self.anim_seq,
        )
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
                    let no_items = menu_row_specs(idx, &this.appearance).is_empty();
                    this.open_menu = if this.open_menu == Some(idx) || no_items {
                        None
                    } else {
                        Some(idx)
                    };
                    this.anim_seq = this.anim_seq.wrapping_add(1);
                    cx.emit(MenuBarEvent::MenuClicked(idx));
                    // Bind this dropdown to the main window's top layer
                    // through the cx registry (see `menu_popup`), or
                    // unbind it when the title closed the menu. Deferred:
                    // a window cannot be re-entered during click dispatch.
                    match this.open_menu {
                        Some(menu) => defer_bind_menu(cx, this.dropdown_binding(menu)),
                        None => defer_unbind_menu(cx),
                    }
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
                    cx.emit(MenuBarEvent::ToolClicked(tool));
                    defer_unbind_menu(cx);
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
