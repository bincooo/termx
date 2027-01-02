//! Root `MainView` GPUI Entity assembling the TermX workspace.
//!
//! Stateful application data lives here. Visual regions are implemented by the
//! sibling `*_v` modules and are composed here.

mod box_drawing;
mod drag_handle;
pub mod dialog;
pub mod menu_popup;
pub mod menu_v;
pub mod opacity;
pub mod panel;
pub mod panel_v;
pub mod settings_popup;
pub mod status_v;
pub mod terminal_popup_v;
pub mod terminal_toolbar_v;
pub mod terminal_v;
pub mod title_v;
pub mod workspace;

use std::rc::Rc;

use gpui::{
    AnyElement, AppContext, Bounds, Context, Decorations, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, ScrollHandle, SharedString, Styled, Window,
    WindowDecorations, WindowHandle, div, prelude::FluentBuilder, px,
};
use term_i18n::{i18n, i18n_args};
use term_theme::{TerminalScheme, Theme, ThemeMode};
use term_ui::layout::LayoutExt;
use term_ui::primitives::dismiss_tooltips;
use term_ui::shell::apply_shadow_margins;
use term_ui::theme::to_hsla;

use crate::actions::{
    DecreaseFontSize, IncreaseFontSize, QuitApp, ResetFontSize, ToggleFocusMode,
    ToggleFooterPanel, ToggleLeftPanel, ToggleRightPanel, ToggleTerminalFullscreen,
};

use crate::shell::{
    dialog::{AboutView, ExplorerPropsView, with_about_options, with_explorer_props_options},
    drag_handle::{DragHandleKind, DragHandleView, HandleEvent, HandleResize},
    menu_popup::MenuDropdownBinding,
    menu_v::{
        ABOUT_CODE, BOLD_TEXT_CODE, CLEAR_RECENT_CODE, HIGHLIGHT_KEYWORDS_CODE,
        SCHEME_ITEM_CODE_BASE, THEME_DARK_CODE,
        THEME_GOLD_CODE, THEME_LIGHT_CODE, MenuBarEvent, MenuBarView, TerminalAppearanceState,
        TerminalSchemeChoice,
    },
    settings_popup::PanelSettingsBinding,
    panel::explorer_popup::{
        FloatingLayerBinding, FloatingMenuCloseHandler, context_menu_layer,
    },
    panel::explorer_v::{ExplorerEvent, ExplorerView},
    panel::filer_v::FilerView,
    panel_v::{PanelEvent, PanelRef, PanelTab, PanelView},
    status_v::{StatusBarEvent, StatusBarView},
    terminal_v::TerminalView,
    title_v::{TitleBarEvent, TitleBarView},
    workspace::{LayoutState, PaneZone},
};

// Transparent margin around every client-side window edge. It also hosts the
// window shadow: the blur radius matches this value so the shadow diffuses
// across the whole margin. On Linux it doubles as the edge-resize hit area.
pub const WINDOW_SHADOW_INSET: f32 = 10.0;

/// `cx` window-handle registry keys for this app's windows (see
/// `term_ui::modal::WindowHandleRegistry`).
pub(crate) const MAIN_WINDOW_KEY: &str = "main-window";
/// Registry key of the About dialog window.
pub(crate) const ABOUT_WINDOW_KEY: &str = "about-window";
/// Registry key of the connection-properties dialog window.
pub(crate) const EXPLORER_PROPS_WINDOW_KEY: &str = "explorer-props-window";
pub use term_ui::shell::DragTarget;

/// Scroll handles and related state owned by `MainView`.
struct ScrollState {
    status_workspace_scroll: ScrollHandle,
}

impl ScrollState {
    fn new() -> Self {
        Self {
            status_workspace_scroll: ScrollHandle::new(),
        }
    }
}

#[derive(Clone, Copy)]
struct SplitGeometry {
    /// Content-local origin of the primary pane on the drag axis.
    origin: f32,
    /// Combined primary/secondary size, excluding the divider.
    span: f32,
}

#[derive(Clone, Copy)]
struct PanelGeometry {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    left_split: SplitGeometry,
    right_split: SplitGeometry,
    footer_split: SplitGeometry,
}

/// Independent handle entities. Edge and normal handles for the same zone have
/// separate state as well, so no two visible handles share activation UI state.
struct DragHandles {
    left_edge: Entity<DragHandleView>,
    left: Entity<DragHandleView>,
    left_split: Entity<DragHandleView>,
    right_edge: Entity<DragHandleView>,
    right: Entity<DragHandleView>,
    right_split: Entity<DragHandleView>,
    footer_edge: Entity<DragHandleView>,
    footer: Entity<DragHandleView>,
    footer_split: Entity<DragHandleView>,
}

impl DragHandles {
    fn new(cx: &mut Context<MainView>) -> Self {
        Self {
            left_edge: cx.new(|_| {
                DragHandleView::new("left-edge-splitter", DragHandleKind::LeftEdge)
            }),
            left: cx.new(|_| DragHandleView::new("left-splitter", DragHandleKind::Left)),
            left_split: cx.new(|_| {
                DragHandleView::new("left-panel-split-divider", DragHandleKind::LeftSplit)
            }),
            right_edge: cx.new(|_| {
                DragHandleView::new("right-edge-splitter", DragHandleKind::RightEdge)
            }),
            right: cx.new(|_| DragHandleView::new("right-splitter", DragHandleKind::Right)),
            right_split: cx.new(|_| {
                DragHandleView::new("right-panel-split-divider", DragHandleKind::RightSplit)
            }),
            footer_edge: cx.new(|_| {
                DragHandleView::new("footer-edge-splitter", DragHandleKind::FooterEdge)
            }),
            footer: cx.new(|_| DragHandleView::new("footer-splitter", DragHandleKind::Footer)),
            footer_split: cx.new(|_| {
                DragHandleView::new("footer-panel-split-divider", DragHandleKind::FooterSplit)
            }),
        }
    }

    fn all(&self) -> [&Entity<DragHandleView>; 9] {
        [
            &self.left_edge,
            &self.left,
            &self.left_split,
            &self.right_edge,
            &self.right,
            &self.right_split,
            &self.footer_edge,
            &self.footer,
            &self.footer_split,
        ]
    }

    fn listeners(&self) -> Vec<AnyElement> {
        self.all()
            .into_iter()
            .map(|handle| {
                DragHandleView::drag_listener((*handle).clone()).into_any_element()
            })
            .collect()
    }
}

pub struct MainView {
    pub focus_handle: FocusHandle,
    pub layout: LayoutState,
    persistence: Option<term_persist::Store>,
    handles: DragHandles,
    pub theme: Theme,
    pub status_message: String,
    title: Entity<TitleBarView>,
    menu_bar: Entity<MenuBarView>,
    left_panel: Entity<PanelView>,
    right_panel: Entity<PanelView>,
    footer_panel: Entity<PanelView>,
    left_panel_secondary: Entity<PanelView>,
    right_panel_secondary: Entity<PanelView>,
    footer_panel_secondary: Entity<PanelView>,
    terminal: Entity<TerminalView>,
    status: Entity<StatusBarView>,
    requested_decorations: Option<bool>,
    native_decorations_active: bool,
    native_window_title: String,
    win_bounds: Option<Bounds<Pixels>>,
    main_window_handle: Option<WindowHandle<MainView>>,
    /// Explorer floating menu bound to this window's top layer, if any
    /// (see `panel::explorer_popup`); bound by views through the cx
    /// registry.
    floating_layer: Option<FloatingLayerBinding>,
    /// Menu-bar dropdown bound to this window's top layer, if any
    /// (see `menu_popup`).
    menu_layer: Option<MenuDropdownBinding>,
    /// Panel settings dropdown bound to this window's top layer, if
    /// any (see `settings_popup`).
    panel_settings_layer: Option<PanelSettingsBinding>,
    panel_geometry: Option<PanelGeometry>,
    window_opacity: u8,
    applied_window_opacity: Option<u8>,
    window_opacity_supported: bool,
    ui_font_size: u8,
    native_title_bar: bool,
    /// Selected custom terminal colour scheme (`.itermcolors` path);
    /// `None` uses the built-in scheme for the active theme mode.
    terminal_scheme_path: Option<String>,
    terminal_scheme_custom: Option<TerminalScheme>,
    /// Scanned custom schemes offered in the Window menu, in menu order.
    terminal_scheme_choices: Vec<TerminalSchemeChoice>,
    bold_text: bool,
    highlight_keywords: bool,
}

impl MainView {
    /// Give keyboard input to the terminal instead of the root workspace when
    /// the window opens. Other child views can explicitly take focus later.
    pub fn focus_initial_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.terminal.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
    }

    /// Dismiss tooltips when the main window loses OS focus.
    pub fn observe_popup_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(window, |_this, window, cx| {
            cx.notify();
            if !window.is_window_active() {
                dismiss_tooltips(cx);
            }
        })
        .detach();
        self.window_opacity_supported = opacity::is_supported(window);
        self.main_window_handle = window.window_handle().downcast::<MainView>();
        // Publish the main window handle in `cx` under a string key so
        // floating menus can look it up there and bind to this top
        // layer instead of rendering inside their owning panel.
        if let Some(handle) = self.main_window_handle {
            term_ui::modal::WindowHandleRegistry::register_window(
                cx,
                MAIN_WINDOW_KEY,
                handle.into(),
            );
        }
    }

    /// Bind a floating menu (e.g. an explorer context menu) to this
    /// window's top layer, replacing any menu bound so far. Called
    /// by the owning view through the window handle it looked up by
    /// key in the cx registry (`term_ui::modal::WindowHandleRegistry`).
    pub(crate) fn bind_floating_layer(
        &mut self,
        binding: FloatingLayerBinding,
        cx: &mut Context<Self>,
    ) {
        self.floating_layer = Some(binding);
        cx.notify();
    }

    /// Unbind the floating menu (picked, or click-away).
    pub(crate) fn unbind_floating_layer(&mut self, cx: &mut Context<Self>) {
        if self.floating_layer.take().is_some() {
            cx.notify();
        }
    }

    /// Bind a menu-bar dropdown (see `menu_popup`) to this window's
    /// top layer, replacing any dropdown bound so far.
    pub(crate) fn bind_menu_layer(
        &mut self,
        binding: MenuDropdownBinding,
        cx: &mut Context<Self>,
    ) {
        self.menu_layer = Some(binding);
        cx.notify();
    }

    /// Unbind the menu-bar dropdown (picked, or click-away).
    pub(crate) fn unbind_menu_layer(&mut self, cx: &mut Context<Self>) {
        if self.menu_layer.take().is_some() {
            cx.notify();
        }
    }

    /// Bind a panel settings dropdown (see `settings_popup`) to
    /// this window's top layer, replacing any bound so far.
    pub(crate) fn bind_panel_settings_layer(
        &mut self,
        binding: PanelSettingsBinding,
        cx: &mut Context<Self>,
    ) {
        self.panel_settings_layer = Some(binding);
        cx.notify();
    }

    /// Unbind the panel settings dropdown (picked, or click-away).
    pub(crate) fn unbind_panel_settings_layer(&mut self, cx: &mut Context<Self>) {
        if self.panel_settings_layer.take().is_some() {
            cx.notify();
        }
    }

    pub fn new(initial_theme: ThemeMode, cx: &mut Context<Self>) -> Self {
        Self::new_with_layout(initial_theme, LayoutState::default(), None, cx)
    }

    /// Build a main view with restored layout and an optional persistent store.
    /// `MainView::new` remains the default, non-persistent constructor.
    pub fn new_with_layout(
        initial_theme: ThemeMode,
        mut layout: LayoutState,
        persistence: Option<term_persist::Store>,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_theme = cx
            .try_global::<term_ui::theme::Theme>()
            .map_or(initial_theme, |t| t.mode);
        term_ui::theme::Theme::set(initial_theme, cx);
        cx.observe_global::<term_ui::theme::Theme>(|wb, cx| {
            let mode = term_ui::theme::Theme::get(cx).mode;
            if wb.theme.mode != mode {
                wb.set_theme_mode(mode, cx);
            }
        })
        .detach();
        layout.theme_mode = initial_theme;
        let theme = Theme::for_mode(initial_theme);
        let terminal_scheme_path = layout
            .terminal_scheme_path
            .clone()
            .filter(|path| !path.trim().is_empty() && path.len() <= 1024);
        let terminal_scheme_custom = terminal_scheme_path
            .as_deref()
            .and_then(Self::load_itermcolors_scheme);
        let bold_text = layout.bold_text;
        let highlight_keywords = layout.highlight_keywords;
        let terminal_scheme_choices =
            Self::scan_terminal_schemes(initial_theme, terminal_scheme_path.as_deref());
        let initial_terminal_scheme = terminal_scheme_custom
            .clone()
            .unwrap_or_else(|| theme.terminal.clone());
        let metrics = theme.metrics;
        let scrolls = ScrollState::new();

        let title = cx.new(move |_| {
            TitleBarView::new_localized("window.title", metrics.window_chrome_height)
        });
        let menu_bar = cx.new(move |_| MenuBarView::new(metrics.menu_bar_height));

        let left_width = layout.left_width;
        let right_width = layout.right_width;
        let footer_height = layout.footer_height;
        let explorer = cx.new(|cx| ExplorerView::with_store(persistence.clone(), cx));
        let explorer_events = explorer.clone();
        let filer = cx.new(|cx| FilerView::new(cx));
        let left_panel = cx.new(move |_| PanelView::new(PaneZone::Left, left_width));
        let right_panel = cx.new(move |_| PanelView::new(PaneZone::Right, right_width));
        let footer_panel = cx.new(move |_| PanelView::new(PaneZone::Footer, footer_height));
        let left_panel_secondary =
            cx.new(move |_| PanelView::new_split(PaneZone::Left, left_width));
        let right_panel_secondary =
            cx.new(move |_| PanelView::new_split(PaneZone::Right, right_width));
        let footer_panel_secondary =
            cx.new(move |_| PanelView::new_split(PaneZone::Footer, footer_height));

        // Every layout panel can open either shared view. The initial tabs
        // preserve the original left Explorer / right Files arrangement;
        // additional tabs are opened from each panel's Settings menu.
        for panel in [
            &left_panel,
            &right_panel,
            &footer_panel,
            &left_panel_secondary,
            &right_panel_secondary,
            &footer_panel_secondary,
        ] {
            panel.update(cx, |panel, _| {
                panel.set_content(explorer.clone(), filer.clone());
            });
        }
        left_panel.update(cx, |panel, _| {
            panel.set_initial_tabs(vec![PanelTab::Explorer]);
        });
        right_panel.update(cx, |panel, _| {
            panel.set_initial_tabs(vec![PanelTab::Files]);
        });
        let terminal_session = terminal_v::local_session(initial_terminal_scheme.clone());
        // Opening a session records it in Open Recent; the menu shows the
        // stored list from the first frame on.
        let recent_sessions = persistence.as_ref().map_or_else(Vec::new, |store| {
            record_recent_session(store, terminal_session.profile())
        });
        menu_bar.update(cx, |view, view_cx| {
            view.set_recent(recent_sessions);
            view_cx.notify();
        });
        let terminal_font_size = layout.font_size_px;
        let terminal = cx.new(move |cx| {
            TerminalView::new(terminal_session, terminal_font_size, initial_terminal_scheme, cx)
        });
        terminal.update(cx, |view, view_cx| {
            view.set_render_bold(bold_text, view_cx);
            view.set_keyword_highlight(highlight_keywords, initial_theme);
        });
        menu_bar.update(cx, |view, _| {
            view.set_terminal_appearance(TerminalAppearanceState {
                theme_mode: initial_theme,
                schemes: terminal_scheme_choices.clone(),
                current_scheme_path: terminal_scheme_path.clone().unwrap_or_default(),
                bold_text,
                highlight_keywords,
            });
        });

        let workspace_scroll = scrolls.status_workspace_scroll.clone();
        let status = cx.new(move |_| {
            StatusBarView::new(
                String::new(),
                1.0,
                metrics.status_bar_height,
                workspace_scroll,
            )
        });

        let handles = DragHandles::new(cx);
        for handle in handles.all() {
            cx.subscribe(handle, |this, _emitter, event, cx| {
                match *event {
                    HandleEvent::Resize(resize) => this.resize_drag_handle(resize),
                    HandleEvent::DragEnded(_) => this.persist_workspace(),
                }
                cx.notify();
            })
            .detach();
        }

        // Subscribe directly to the child views' typed events.
        cx.subscribe(&title, |this, _emitter, event, cx| {
            match *event {
                TitleBarEvent::Close => {
                    this.persist_workspace();
                    cx.quit();
                }
            }
        })
        .detach();

        // Menu titles and tool buttons manage their own open/close state; item
        // clicks are routed to the actions that own them.
        cx.subscribe(&menu_bar, |this, _emitter, event, cx| {
            match *event {
                MenuBarEvent::MenuClicked(_) | MenuBarEvent::ToolClicked(_) => {
                    this.close_panel_settings(None, cx);
                }
                MenuBarEvent::MenuItemClicked(code) => {
                    this.close_panel_settings(None, cx);
                    this.open_menu_item(code, cx);
                }
            }
        })
        .detach();

        for panel in [
            &left_panel,
            &right_panel,
            &footer_panel,
            &left_panel_secondary,
            &right_panel_secondary,
            &footer_panel_secondary,
        ] {
            cx.subscribe(panel, |this, _emitter, event, cx| {
                match *event {
                    PanelEvent::Close(reference) => {
                        if reference.index == 0 {
                            this.layout.set_panel_visible(reference.zone, false);
                            this.layout.set_panel_split(reference.zone, false);
                        } else {
                            // Closing the secondary pane simply restores the
                            // original single-panel layout.
                            this.layout.set_panel_split(reference.zone, false);
                        }
                        this.persist_workspace();
                        cx.notify();
                    }
                    PanelEvent::SettingsOpened(reference) => {
                        this.close_panel_settings(Some(reference), cx);
                        this.unbind_menu_layer(cx);
                        this.menu_bar.update(cx, |view, view_cx| {
                            view.close(view_cx);
                        });
                        cx.notify();
                    }
                    PanelEvent::Split(reference) => {
                        if reference.index == 0 {
                            this.layout.set_panel_visible(reference.zone, true);
                            this.layout.set_panel_split(reference.zone, true);
                            this.persist_workspace();
                            cx.notify();
                        }
                    }
                    PanelEvent::TabSelected(reference, tab) => {
                        this.close_tab_elsewhere(reference, tab, cx);
                        cx.notify();
                    }
                }
            })
            .detach();
        }

        let explorer_for_dialog = explorer_events.clone();
        cx.subscribe(&explorer_events, move |this, _emitter, event, cx| {
            match event {
                ExplorerEvent::OpenConnection(profile)
                | ExplorerEvent::ConnectionAdded(profile) => {
                    this.open_connection(profile.clone(), cx);
                }
                ExplorerEvent::NewConnectionRequested(folder_id) => {
                    this.open_explorer_props_window(
                        explorer_for_dialog.clone(),
                        folder_id.clone(),
                        cx,
                    );
                }
                ExplorerEvent::EditConnectionRequested(profile) => {
                    this.open_explorer_props_edit_window(
                        explorer_for_dialog.clone(),
                        profile.clone(),
                        cx,
                    );
                }
            }
        })
        .detach();

        cx.subscribe(&status, |this, _emitter, event, cx| {
            match *event {
                StatusBarEvent::ThemeSelected(mode) => {
                    this.set_theme_mode(mode, cx);
                }
            }
        })
        .detach();

        Self {
            focus_handle: cx.focus_handle(),
            layout,
            persistence,
            handles,
            theme,
            status_message: String::new(),
            title,
            menu_bar,
            left_panel,
            right_panel,
            footer_panel,
            left_panel_secondary,
            right_panel_secondary,
            footer_panel_secondary,
            terminal,
            status,
            requested_decorations: None,
            native_decorations_active: false,
            native_window_title: String::new(),
            win_bounds: None,
            main_window_handle: None,
            floating_layer: None,
            menu_layer: None,
            panel_settings_layer: None,
            panel_geometry: None,
            window_opacity: 100,
            applied_window_opacity: None,
            window_opacity_supported: false,
            ui_font_size: 13,
            native_title_bar: false,
            terminal_scheme_path,
            terminal_scheme_custom,
            terminal_scheme_choices,
            bold_text,
            highlight_keywords,
        }
    }

    /// Save the current workspace document without terminating the app.
    fn persist_workspace(&mut self) {
        if let Some(bounds) = self.win_bounds {
            self.layout.set_window_size(
                bounds.size.width / px(1.0),
                bounds.size.height / px(1.0),
            );
            self.layout.clamp_sizes();
        }
        if let Some(store) = &self.persistence {
            if let Err(error) = store.save_workspace(&self.layout) {
                log::warn!("Could not persist workspace: {error}");
            }
        }
    }

    pub fn request_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.win_bounds = Some(window.window_bounds().get_bounds());
        term_ui::modal::WindowHandleRegistry::unregister_window(cx, MAIN_WINDOW_KEY);
        self.persist_workspace();
        cx.quit();
    }

    /// Route a dropdown menu item click to the action that owns it.
    pub fn open_menu_item(&mut self, code: usize, cx: &mut Context<Self>) {
        if code == ABOUT_CODE {
            self.open_about_window(cx);
        } else if code == CLEAR_RECENT_CODE {
            self.clear_recent_sessions(cx);
        } else if code == THEME_DARK_CODE {
            self.set_theme_mode(ThemeMode::Dark, cx);
        } else if code == THEME_LIGHT_CODE {
            self.set_theme_mode(ThemeMode::Light, cx);
        } else if code == THEME_GOLD_CODE {
            self.set_theme_mode(ThemeMode::Gold, cx);
        } else if code == BOLD_TEXT_CODE {
            self.toggle_bold_text(cx);
        } else if code == HIGHLIGHT_KEYWORDS_CODE {
            self.toggle_highlight_keywords(cx);
        } else if code >= SCHEME_ITEM_CODE_BASE {
            self.select_terminal_scheme_by_index(code - SCHEME_ITEM_CODE_BASE, cx);
        }
    }

    /// Open a profile from the shell explorer as a new terminal tab.
    fn open_connection(
        &mut self,
        profile: term_terminal::ConnectionProfile,
        cx: &mut Context<Self>,
    ) {
        let scheme = self.effective_terminal_scheme();
        let opened = self.terminal.update(cx, |terminal, terminal_cx| {
            terminal.open_profile(profile.clone(), scheme, terminal_cx)
        });
        if !opened {
            self.status_message = i18n("explorer.error.session").to_owned();
            cx.notify();
            return;
        }

        // Opening from the explorer follows the same recent-session path as
        // the startup local session, so the menu stays in sync with the store.
        if let Some(store) = self.persistence.clone() {
            let recent = record_recent_session(&store, &profile);
            self.menu_bar.update(cx, |view, view_cx| {
                view.set_recent(recent);
                view_cx.notify();
            });
        }
        cx.notify();
    }

    /// Empty the Open Recent list in the store and in the menu.
    fn clear_recent_sessions(&mut self, cx: &mut Context<Self>) {
        if let Some(store) = &self.persistence {
            if let Err(error) = store.save_recent(&term_persist::RecentSessions::default()) {
                log::warn!("Could not persist recent sessions: {error}");
            }
        }
        self.menu_bar.update(cx, |view, view_cx| {
            view.set_recent(Vec::new());
            view_cx.notify();
        });
    }

    /// All panel instances in a stable order, including split panes.
    fn panel_list(&self) -> [(PanelRef, &Entity<PanelView>); 6] {
        [
            (
                PanelRef {
                    zone: PaneZone::Left,
                    index: 0,
                },
                &self.left_panel,
            ),
            (
                PanelRef {
                    zone: PaneZone::Right,
                    index: 0,
                },
                &self.right_panel,
            ),
            (
                PanelRef {
                    zone: PaneZone::Footer,
                    index: 0,
                },
                &self.footer_panel,
            ),
            (
                PanelRef {
                    zone: PaneZone::Left,
                    index: 1,
                },
                &self.left_panel_secondary,
            ),
            (
                PanelRef {
                    zone: PaneZone::Right,
                    index: 1,
                },
                &self.right_panel_secondary,
            ),
            (
                PanelRef {
                    zone: PaneZone::Footer,
                    index: 1,
                },
                &self.footer_panel_secondary,
            ),
        ]
    }

    /// Keep at most one panel settings menu open. `except` is the panel that
    /// just requested its menu; `None` closes all of them.
    fn close_panel_settings(&mut self, except: Option<PanelRef>, cx: &mut Context<Self>) {
        // The bound settings dropdown follows the same rule: keep it only
        // when it belongs to the panel that just opened its menu.
        let keep_binding = matches!(
            &self.panel_settings_layer,
            Some(binding) if except == Some(binding.panel_ref)
        );
        if !keep_binding && self.panel_settings_layer.take().is_some() {
            cx.notify();
        }
        let panels = self.panel_list();
        for (reference, panel) in panels {
            if except == Some(reference) {
                continue;
            }
            panel.update(cx, |view, view_cx| {
                view.close_settings_menu(view_cx);
            });
        }
    }

    /// Enforce one open instance of each panel tab type across all zones.
    /// Closing a tab here is local only; it does not emit another selection
    /// event, so moving a tab cannot recurse through the parent subscription.
    fn close_tab_elsewhere(
        &mut self,
        except: PanelRef,
        tab: PanelTab,
        cx: &mut Context<Self>,
    ) {
        for (reference, panel) in self.panel_list() {
            if reference == except {
                continue;
            }
            panel.update(cx, |view, view_cx| {
                view.close_tab(tab, view_cx);
            });
        }
    }

    /// Open the `About TermX` dialog window, centered on the main window.
    fn open_about_window(&self, cx: &mut Context<Self>) {
        let options = with_about_options(self.win_bounds, cx);
        cx.open_window(options, |window, cx| {
            window.set_client_inset(px(WINDOW_SHADOW_INSET));
            term_ui::modal::WindowHandleRegistry::register_window(
                cx,
                ABOUT_WINDOW_KEY,
                window.window_handle(),
            );
            cx.new(|vcx| AboutView::new(vcx))
        })
        .detach();
    }

    /// Open the new-connection dialog window, centered on the main
    /// window. The dialog saves back into the explorer, which emits
    /// `ConnectionAdded`, handled above as "Save and connect".
    fn open_explorer_props_window(
        &self,
        explorer: Entity<ExplorerView>,
        folder_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let options = with_explorer_props_options(self.win_bounds, cx);
        cx.open_window(options, move |window, cx| {
            window.set_client_inset(px(WINDOW_SHADOW_INSET));
            term_ui::modal::WindowHandleRegistry::register_window(
                cx,
                EXPLORER_PROPS_WINDOW_KEY,
                window.window_handle(),
            );
            cx.new(move |vcx| ExplorerPropsView::with_folder(explorer, folder_id, vcx))
        })
        .detach();
    }

    /// Open the connection-properties dialog for an existing
    /// profile (from a session row's **Properties…** menu item),
    /// editing it in place rather than adding a new one.
    fn open_explorer_props_edit_window(
        &self,
        explorer: Entity<ExplorerView>,
        profile: term_terminal::ConnectionProfile,
        cx: &mut Context<Self>,
    ) {
        let options = with_explorer_props_options(self.win_bounds, cx);
        cx.open_window(options, move |window, cx| {
            window.set_client_inset(px(WINDOW_SHADOW_INSET));
            term_ui::modal::WindowHandleRegistry::register_window(
                cx,
                EXPLORER_PROPS_WINDOW_KEY,
                window.window_handle(),
            );
            cx.new(move |vcx| ExplorerPropsView::with_profile(explorer, profile, vcx))
        })
        .detach();
    }

    pub fn sync_ui_font_metrics(&mut self) {
        let size = self.ui_font_size as f32;
        self.theme.metrics.ui_font_size = size;
        self.theme.metrics.ui_font_small = (size * 11.0 / 12.0).round();
    }

    /// Terminal scheme honoring a validated `.itermcolors` override; absent
    /// or invalid overrides fall back to the active theme mode's built-in
    /// scheme. Mirrors the gpui branch's `effective_terminal_scheme`.
    fn effective_terminal_scheme(&self) -> TerminalScheme {
        self.terminal_scheme_custom
            .clone()
            .unwrap_or_else(|| self.theme.terminal.clone())
    }

    /// Directory holding user `.itermcolors` schemes for a theme folder
    /// (`~/.termx/themes/black|white/`), mirroring the gpui branch layout.
    fn terminal_themes_dir(folder: &str) -> std::path::PathBuf {
        term_persist::default_config_dir().join("themes").join(folder)
    }

    /// Whether `path` is one of the reserved built-in preset files written by
    /// [`Self::generate_builtin_terminal_themes`]; those stay represented by
    /// the built-in schemes and are not offered as custom choices.
    fn is_builtin_terminal_theme_path(path: &std::path::Path) -> bool {
        let themes = term_persist::default_config_dir().join("themes");
        [
            ("black", "TermX Dark.itermcolors"),
            ("white", "TermX Light.itermcolors"),
        ]
        .iter()
        .any(|(folder, name)| {
            path.parent() == Some(themes.join(folder).as_path())
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s.eq_ignore_ascii_case(name))
        })
    }

    /// Validate without mutating live settings. The byte limit is enforced while reading,
    /// not after an arbitrarily large file has already been allocated.
    pub(crate) fn read_terminal_scheme(
        path: &str,
    ) -> Result<Option<TerminalScheme>, String> {
        use std::io::Read;
        const MAX_BYTES: u64 = 1024 * 1024;
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        if trimmed.len() > 1024 {
            return Err("Scheme path exceeds 1024 bytes".to_owned());
        }
        let metadata =
            std::fs::metadata(trimmed).map_err(|e| format!("Cannot inspect scheme file: {e}"))?;
        if !metadata.is_file() {
            return Err("Scheme path is not a regular file".to_owned());
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // A file swapped for a FIFO after metadata must not block the UI at open.
            options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
        }
        let file = options
            .open(trimmed)
            .map_err(|e| format!("Cannot open scheme file: {e}"))?;
        if !file
            .metadata()
            .map_err(|e| format!("Cannot inspect scheme file: {e}"))?
            .is_file()
        {
            return Err("Scheme path is not a regular file".to_owned());
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Cannot read scheme file: {e}"))?;
        if bytes.len() > MAX_BYTES as usize {
            return Err("Scheme file exceeds 1 MiB".to_owned());
        }
        let text =
            String::from_utf8(bytes).map_err(|_| "Scheme file is not valid UTF-8".to_owned())?;
        term_theme::itermcolors::parse_itermcolors(&text).map(Some)
    }

    /// On startup, invalid or missing files fall back to the theme scheme.
    fn load_itermcolors_scheme(path: &str) -> Option<TerminalScheme> {
        Self::read_terminal_scheme(path).ok().flatten()
    }

    /// Scan the themes folder for `theme_mode` and build the menu choices.
    /// A saved path that no longer resolves to a scanned file is preserved
    /// as a trailing choice rather than silently discarded.
    fn scan_terminal_schemes(
        theme_mode: ThemeMode,
        current_path: Option<&str>,
    ) -> Vec<TerminalSchemeChoice> {
        let current = current_path.unwrap_or_default();
        let folder = if theme_mode == ThemeMode::Light {
            "white"
        } else {
            "black"
        };
        let dir = Self::terminal_themes_dir(folder);
        let mut choices = Vec::new();
        if let Err(error) = std::fs::create_dir_all(&dir) {
            log::warn!("Cannot create terminal themes folder {}: {error}", dir.display());
        } else if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut paths: Vec<_> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("itermcolors"))
                        && path.is_file()
                        && !Self::is_builtin_terminal_theme_path(path)
                })
                .take(256)
                .collect();
            paths.sort_by_cached_key(|path| {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase()
            });
            for path in paths {
                let Some(path_str) = path.to_str() else {
                    continue;
                };
                let label = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or(path_str)
                    .to_owned();
                let available = matches!(Self::read_terminal_scheme(path_str), Ok(Some(_)));
                choices.push(TerminalSchemeChoice {
                    path: path_str.to_owned(),
                    label,
                    available,
                });
            }
        }
        if !current.is_empty() && !choices.iter().any(|choice| choice.path == current) {
            let label = std::path::Path::new(current)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(current)
                .to_owned();
            choices.push(TerminalSchemeChoice {
                path: current.to_owned(),
                label,
                available: Self::load_itermcolors_scheme(current).is_some(),
            });
        }
        choices
    }

    /// Write the built-in palettes into `~/.termx/themes/` at startup so
    /// saved scheme paths and external tools can resolve them. Existing
    /// files are never overwritten.
    pub fn generate_builtin_terminal_themes() {
        let base = term_persist::default_config_dir().join("themes");
        for (folder, name, scheme) in [
            ("black", "TermX Dark.itermcolors", TerminalScheme::dark()),
            ("white", "TermX Light.itermcolors", TerminalScheme::light()),
        ] {
            let dir = base.join(folder);
            let path = dir.join(name);
            if path.exists() {
                continue;
            }
            if std::fs::create_dir_all(&dir).is_err() {
                continue;
            }
            let text = term_theme::itermcolors::serialize_itermcolors(&scheme);
            let _ = std::fs::write(&path, text);
        }
    }

    /// Push the current appearance state into the Window menu checkmarks.
    fn sync_terminal_appearance_menu(&mut self, cx: &mut Context<Self>) {
        let appearance = TerminalAppearanceState {
            theme_mode: self.theme.mode,
            schemes: self.terminal_scheme_choices.clone(),
            current_scheme_path: self.terminal_scheme_path.clone().unwrap_or_default(),
            bold_text: self.bold_text,
            highlight_keywords: self.highlight_keywords,
        };
        self.menu_bar
            .update(cx, |view, _| view.set_terminal_appearance(appearance));
    }

    /// Apply a custom terminal scheme choice (empty path = built-in).
    /// Invalid files keep the current scheme and report the error.
    fn select_terminal_scheme(&mut self, path: String, cx: &mut Context<Self>) {
        match Self::read_terminal_scheme(&path) {
            Ok(maybe_scheme) => {
                let trimmed = path.trim();
                let label = if trimmed.is_empty() {
                    self.terminal_scheme_custom = None;
                    self.terminal_scheme_path = None;
                    i18n("menu_bar.window_option.terminal_scheme_default").to_owned()
                } else {
                    self.terminal_scheme_custom = maybe_scheme;
                    self.terminal_scheme_path = Some(trimmed.to_owned());
                    std::path::Path::new(trimmed)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(trimmed)
                        .to_owned()
                };
                self.layout.terminal_scheme_path = self.terminal_scheme_path.clone();
                let scheme = self.effective_terminal_scheme();
                self.terminal.update(cx, |view, _| {
                    view.set_scheme(scheme);
                });
                self.persist_workspace();
                self.sync_terminal_appearance_menu(cx);
                self.status_message =
                    i18n_args("terminal_scheme.switched", &[("scheme", &label)]);
            }
            Err(error) => {
                self.status_message =
                    i18n_args("terminal_scheme.invalid", &[("error", &error)]);
            }
        }
        cx.notify();
    }

    /// Resolve a Window-menu scheme row (0 = built-in, then scanned choices).
    fn select_terminal_scheme_by_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let path = if index == 0 {
            String::new()
        } else {
            match self.terminal_scheme_choices.get(index - 1) {
                Some(choice) => choice.path.clone(),
                None => return,
            }
        };
        self.select_terminal_scheme(path, cx);
    }

    fn toggle_bold_text(&mut self, cx: &mut Context<Self>) {
        self.bold_text = !self.bold_text;
        self.layout.bold_text = self.bold_text;
        let bold = self.bold_text;
        self.terminal
            .update(cx, |view, view_cx| view.set_render_bold(bold, view_cx));
        self.persist_workspace();
        self.sync_terminal_appearance_menu(cx);
        cx.notify();
    }

    /// Toggle gpui-style keyword highlighting in every terminal engine
    /// and persist the choice (mirrors the gpui View-menu item).
    fn toggle_highlight_keywords(&mut self, cx: &mut Context<Self>) {
        self.highlight_keywords = !self.highlight_keywords;
        self.layout.highlight_keywords = self.highlight_keywords;
        let enabled = self.highlight_keywords;
        let mode = self.theme.mode;
        self.terminal
            .update(cx, |view, _| view.set_keyword_highlight(enabled, mode));
        self.persist_workspace();
        self.sync_terminal_appearance_menu(cx);
        cx.notify();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        term_ui::theme::Theme::set(mode, cx);
        self.layout.theme_mode = mode;
        self.theme = Theme::for_mode(mode);
        self.sync_ui_font_metrics();
        let terminal_scheme = self.effective_terminal_scheme();
        let highlight_keywords = self.highlight_keywords;
        self.terminal.update(cx, |view, _| {
            view.set_scheme(terminal_scheme);
            view.set_keyword_highlight(highlight_keywords, mode);
        });
        self.terminal_scheme_choices =
            Self::scan_terminal_schemes(mode, self.terminal_scheme_path.as_deref());
        self.sync_terminal_appearance_menu(cx);
        self.status_message =
            i18n_args("theme.switched", &[("theme", i18n(mode.label()))]);
        cx.notify();
    }

    pub fn update_terminal_font_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.layout.font_size_px = (self.layout.font_size_px + delta).clamp(10.0, 24.0);
        let sz = self.layout.font_size_px;
        self.status_message = i18n_args(
            "font.size_status",
            &[("size", &format!("{sz:.0}"))],
        );
        self.terminal.update(cx, |view, terminal_cx| {
            view.set_font_size(sz, terminal_cx);
        });
        cx.notify();
    }

    pub fn ui_font_family(window: &Window) -> SharedString {
        if let Some(font) = term_ui::typography::resolve_ui_font_override(window) {
            return font;
        }
        static UI_FONT: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
        UI_FONT
            .get_or_init(|| {
                let names = window.text_system().all_font_names();
                #[cfg(target_os = "windows")]
                let preferred = [
                    "Microsoft YaHei",
                    "DejaVu Sans Mono",
                    "Noto Sans CJK SC",
                    "sans-serif",
                ];
                #[cfg(not(target_os = "windows"))]
                let preferred = [
                    "DejaVu Sans Mono",
                    "Noto Sans Mono",
                    "Noto Sans CJK SC",
                    "Noto Sans",
                    "sans-serif",
                ];
                for wanted in preferred {
                    if let Some(found) = names.iter().find(|name| name.eq_ignore_ascii_case(wanted))
                    {
                        return SharedString::from(found.clone());
                    }
                }
                SharedString::from("sans-serif")
            })
            .clone()
    }
}

impl MainView {
    /// Apply an outer panel resize from an independent drag handle.
    fn resize_panel(&mut self, resize: HandleResize) {
        let m = self.theme.metrics;
        let Some(geometry) = self.panel_geometry else {
            return;
        };
        let zone = resize.kind.zone();
        let x = resize.position_x - geometry.left;
        let y = resize.position_y - geometry.top;
        let splitter_half = m.splitter_hairline * 0.5;
        match zone {
            PaneZone::Left => {
                let proposed_w = x - splitter_half;
                if proposed_w < m.panel_min_width {
                    self.layout.set_panel_visible(PaneZone::Left, false);
                } else {
                    self.layout.set_panel_visible(PaneZone::Left, true);
                    self.layout.left_width = proposed_w;
                    self.layout.clamp_sizes();
                }
            }
            PaneZone::Right => {
                let right_col_x = if self.layout.panel_visible(PaneZone::Left) {
                    self.layout.left_width + m.splitter_hairline
                } else {
                    m.splitter_hairline
                };
                let right_col_w = (geometry.width - right_col_x).max(m.panel_min_width);
                let proposed_w = (geometry.width - x) - splitter_half;
                if proposed_w < m.panel_min_width {
                    self.layout.set_panel_visible(PaneZone::Right, false);
                } else if right_col_w - proposed_w - m.splitter_hairline >= 200.0 {
                    self.layout.set_panel_visible(PaneZone::Right, true);
                    self.layout.right_width = proposed_w;
                    self.layout.clamp_sizes();
                }
            }
            PaneZone::Footer => {
                let status_h = if self.layout.status_bar_visible {
                    m.status_bar_height
                } else {
                    0.0
                };
                let proposed_footer_h = (geometry.height - status_h - y) - splitter_half;
                if proposed_footer_h < m.footer_panel_min_height {
                    self.layout.set_panel_visible(PaneZone::Footer, false);
                } else {
                    self.layout.set_panel_visible(PaneZone::Footer, true);
                    self.layout.footer_height = proposed_footer_h;
                    self.layout.clamp_sizes();
                }
            }
        }
    }

    /// Route an independent handle event to either an outer panel resize or an
    /// internal split-pane resize.
    fn resize_drag_handle(&mut self, resize: HandleResize) {
        if resize.kind.is_split() {
            self.resize_split(resize.kind.zone(), resize);
        } else {
            self.resize_panel(resize);
        }
    }

    /// Resize either stacked side-panel panes or the footer's side-by-side
    /// panes using the pointer's absolute position and the saved split span.
    fn resize_split(&mut self, zone: PaneZone, resize: HandleResize) {
        let Some(geometry) = self.panel_geometry else {
            return;
        };
        let split = match zone {
            PaneZone::Left => geometry.left_split,
            PaneZone::Right => geometry.right_split,
            PaneZone::Footer => geometry.footer_split,
        };
        let m = self.theme.metrics;
        let pointer = if zone == PaneZone::Footer {
            resize.position_x - geometry.left
        } else {
            resize.position_y - geometry.top
        };
        let relative = pointer - split.origin;
        let available = split.span;
        if available <= 0.0 {
            return;
        }

        let minimum = if zone == PaneZone::Footer {
            m.panel_min_width
        } else {
            m.footer_panel_min_height
        };
        let min_pane = minimum.min(available * 0.5);
        let max_primary = (available - min_pane).max(min_pane);
        let primary = (relative - m.splitter_hairline * 0.5).clamp(min_pane, max_primary);
        self.layout.set_split_ratio(zone, primary / available);
    }

    /// Keep the file browser attached to the active terminal tab. The filer
    /// ignores an unchanged profile, so this is safe to call during render.
    fn sync_filer(&self, cx: &mut Context<Self>) {
        let profile = self.terminal.read(cx).active_profile().cloned();
        let Some(profile) = profile else {
            return;
        };
        let filer = self.right_panel.read(cx).filer();
        if let Some(filer) = filer {
            filer.update(cx, |view, view_cx| {
                view.set_profile(&profile, view_cx);
            });
        }
    }

    /// Keep child props aligned with the parent's layout state. Child views
    /// still read theme values from their own GPUI context.
    fn sync_child_props(&mut self, cx: &mut Context<Self>, status_width: f32) {
        let left_width = self.layout.left_width;
        let right_width = self.layout.right_width;
        let footer_height = self.layout.footer_height;
        let left_split = self.layout.panel_split(PaneZone::Left);
        let right_split = self.layout.panel_split(PaneZone::Right);
        let footer_split = self.layout.panel_split(PaneZone::Footer);
        self.left_panel.update(cx, |view, cx| {
            view.set_size(left_width, cx);
            view.set_split_pane(false, cx);
        });
        self.left_panel_secondary.update(cx, |view, cx| {
            view.set_size(left_width, cx);
            view.set_split_pane(left_split, cx);
        });
        self.right_panel.update(cx, |view, cx| {
            view.set_size(right_width, cx);
            view.set_split_pane(false, cx);
        });
        self.right_panel_secondary.update(cx, |view, cx| {
            view.set_size(right_width, cx);
            view.set_split_pane(right_split, cx);
        });
        self.footer_panel.update(cx, |view, cx| {
            view.set_size(footer_height, cx);
            view.set_split_pane(false, cx);
        });
        self.footer_panel_secondary.update(cx, |view, cx| {
            view.set_size(footer_height, cx);
            view.set_split_pane(footer_split, cx);
        });
        self.status.update(cx, |view, cx| {
            view.set_width(status_width, cx);
        });
    }

}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cfg!(target_os = "linux") && self.requested_decorations != Some(self.native_title_bar) {
            self.requested_decorations = Some(self.native_title_bar);
            window.request_decorations(if self.native_title_bar {
                WindowDecorations::Server
            } else {
                WindowDecorations::Client
            });
        }
        self.native_decorations_active =
            cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server);
        if self.native_decorations_active && self.native_window_title != "TermX" {
            window.set_window_title("TermX");
            self.native_window_title = "TermX".to_owned();
        }

        let desired_opacity = self
            .window_opacity
            .clamp(opacity::MIN_WINDOW_OPACITY, opacity::MAX_WINDOW_OPACITY);
        if self.window_opacity_supported && self.applied_window_opacity != Some(desired_opacity) {
            match opacity::apply(window, desired_opacity) {
                Ok(()) => self.applied_window_opacity = Some(desired_opacity),
                Err(error) => {
                    log::warn!("Failed to apply window opacity: {error}");
                    self.applied_window_opacity = Some(desired_opacity);
                }
            }
        }
        let ui = self.theme.ui;
        let m = self.theme.metrics;
        self.win_bounds = Some(window.window_bounds().get_bounds());
        let win_bounds = window.bounds();
        // Shadows occupy transparent client-side margins. Keep all main view geometry
        // in content-local coordinates, while GPUI events and anchors are window-local.
        let (left, right, top, bottom) = apply_shadow_margins(window, WINDOW_SHADOW_INSET);
        let win_w: f32 = (win_bounds.size.width / px(1.0) - left - right).max(1.0);
        let win_h: f32 = (win_bounds.size.height / px(1.0) - top - bottom).max(1.0);
        let chrome_height = if self.native_decorations_active {
            0.0
        } else {
            m.window_chrome_height
        };
        let status_visible = self.layout.status_bar_visible;
        let show_panels = !self.layout.terminal_fullscreen;
        let left_split = self.layout.panel_split(PaneZone::Left);
        let right_split = self.layout.panel_split(PaneZone::Right);
        let footer_split = self.layout.panel_split(PaneZone::Footer);
        let left_width = self.layout.left_width;
        let right_width = self.layout.right_width;
        let footer_height = self.layout.footer_height;
        // The footer spans the center and right columns. Account for the left
        // panel (or its collapsed edge splitter) when measuring its width.
        let footer_left = if show_panels {
            if self.layout.panel_visible(PaneZone::Left) {
                left_width + m.splitter_hairline
            } else {
                m.splitter_hairline
            }
        } else {
            0.0
        };
        let footer_width = (win_w - footer_left).max(1.0);
        let footer_visible = self.layout.panel_visible(PaneZone::Footer);
        let status_height = if status_visible {
            m.status_bar_height
        } else {
            0.0
        };
        let body_top = chrome_height + m.menu_bar_height;
        let body_height = (win_h - chrome_height - m.menu_bar_height - status_height).max(1.0);
        let footer_outer_space = if show_panels {
            if footer_visible {
                m.splitter_hairline + footer_height
            } else {
                m.splitter_hairline
            }
        } else {
            0.0
        };
        let right_body_height = (body_height - footer_outer_space).max(1.0);
        let left_split_geometry = SplitGeometry {
            origin: body_top,
            span: (body_height - m.splitter_hairline).max(0.0),
        };
        let right_split_geometry = SplitGeometry {
            origin: body_top,
            span: (right_body_height - m.splitter_hairline).max(0.0),
        };
        let footer_available_width = (footer_width - m.splitter_hairline).max(0.0);
        let footer_split_geometry = SplitGeometry {
            origin: footer_left,
            span: footer_available_width,
        };
        self.panel_geometry = Some(PanelGeometry {
            left,
            top,
            width: win_w,
            height: win_h,
            left_split: left_split_geometry,
            right_split: right_split_geometry,
            footer_split: footer_split_geometry,
        });
        let left_primary_height = left_split_geometry.span
            * self
                .layout
                .split_ratio(PaneZone::Left)
                .clamp(0.0, 1.0);
        let right_primary_height = right_split_geometry.span
            * self
                .layout
                .split_ratio(PaneZone::Right)
                .clamp(0.0, 1.0);
        let footer_primary_width = footer_split_geometry.span
            * self
                .layout
                .split_ratio(PaneZone::Footer)
                .clamp(0.0, 1.0);
        let left_primary_slot_height = if left_split {
            left_primary_height
        } else {
            body_height
        };
        let right_primary_slot_height = if right_split {
            right_primary_height
        } else {
            right_body_height
        };
        let footer_primary_slot_width = if footer_split {
            footer_primary_width
        } else {
            footer_width
        };
        // The terminal history list is a detached floating layer mounted at
        // the main-view top layer. It fits itself inside the terminal viewport
        // and the window content area so it is never clipped by the window edge.
        // Its snapshot is rebuilt per frame from the terminal's live input
        // state (see `terminal_popup_v::HistorySnapshot`).
        let history_snapshot = self.terminal.read(cx).history_snapshot();
        let terminal_history_layer = terminal_popup_v::history_dropdown_layer(
            history_snapshot.as_ref(),
            &self.terminal.downgrade(),
            left,
            top,
            win_w,
            win_h,
            window,
            cx,
        );
        // Floating menus bound through the cx handle registry (see
        // `panel::explorer_popup`), mounted on the same detached top layer
        // so they are never clipped by their owning panel.
        let floating_close: FloatingMenuCloseHandler = {
            let main = cx.weak_entity();
            Rc::new(move |cx| {
                let _ = main.update(cx, |main, mcx| main.unbind_floating_layer(mcx));
            })
        };
        let floating_layer_element = context_menu_layer(
            self.floating_layer.as_ref(),
            &floating_close,
            left,
            top,
            win_w,
            win_h,
            cx,
        );

        // Menu-bar dropdown bound through the cx handle registry (see
        // `menu_popup`), mounted on the same detached top layer. The
        // host close handler unbinds it and clears the menu bar mirror.
        let menu_close: FloatingMenuCloseHandler = {
            let main = cx.weak_entity();
            let menu_bar = self.menu_bar.downgrade();
            Rc::new(move |cx| {
                let _ = main.update(cx, |main, mcx| main.unbind_menu_layer(mcx));
                let _ = menu_bar.update(cx, |this, cx| this.close(cx));
            })
        };
        let menu_layer_element = match &self.menu_layer {
            Some(binding) => menu_popup::dropdown_layer(
                binding,
                &menu_close,
                &cx.weak_entity(),
                &self.menu_bar.downgrade(),
                chrome_height,
                win_w,
                win_h,
                window,
                cx,
            ),
            None => div().into_any_element(),
        };

        // Panel settings dropdown bound through the cx handle registry
        // (see `settings_popup`), on the same detached top layer.
        // The host close handler unbinds it and clears the owning
        // panel's mirror.
        let panel_settings_layer_element = match &self.panel_settings_layer {
            Some(binding) => {
                let panel_entity = self
                    .panel_list()
                    .iter()
                    .find_map(|(reference, entity)| {
                        (*reference == binding.panel_ref).then(|| (*entity).clone())
                    });
                match panel_entity {
                    Some(panel_entity) => {
                        let panel_weak = panel_entity.downgrade();
                        let close_main = cx.weak_entity();
                        let close_panel = panel_weak.clone();
                        let panel_close: FloatingMenuCloseHandler =
                            Rc::new(move |cx| {
                                let _ = close_main.update(cx, |main, mcx| {
                                    main.unbind_panel_settings_layer(mcx)
                                });
                                let _ = close_panel.update(cx, |this, cx| {
                                    this.close_settings_menu(cx)
                                });
                            });
                        settings_popup::settings_layer(
                            binding,
                            &panel_close,
                            &cx.weak_entity(),
                            &panel_weak,
                            left,
                            top,
                            win_w,
                            win_h,
                            window,
                            cx,
                        )
                    }
                    None => div().into_any_element(),
                }
            }
            None => div().into_any_element(),
        };

        self.sync_filer(cx);
        self.sync_child_props(cx, win_w);

        let content = div()
            .id("termx-root")
            .track_focus(&self.focus_handle)
            .font_family(Self::ui_font_family(window))
            .text_color(to_hsla(ui.ink))
            .text_size(px(m.ui_font_size))
            // Global GPUI Actions
            .on_action(cx.listener(|this, _: &ToggleLeftPanel, _, cx| {
                this.layout.set_panel_visible(PaneZone::Left, !this.layout.panel_visible(PaneZone::Left));
                this.persist_workspace();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| {
                this.layout.set_panel_visible(PaneZone::Right, !this.layout.panel_visible(PaneZone::Right));
                this.persist_workspace();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFooterPanel, _, cx| {
                this.layout.set_panel_visible(PaneZone::Footer, !this.layout.panel_visible(PaneZone::Footer));
                this.persist_workspace();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminalFullscreen, _, cx| {
                this.layout.terminal_fullscreen = !this.layout.terminal_fullscreen;
                this.persist_workspace();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFocusMode, _, cx| {
                this.status_message = i18n("status.focus_mode_removed").to_owned();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &IncreaseFontSize, _, cx| {
                this.update_terminal_font_size(1.0, cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.update_terminal_font_size(-1.0, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| {
                let delta = this.theme.metrics.terminal_font_size - this.layout.font_size_px;
                this.update_terminal_font_size(delta, cx);
            }))
            .on_action(cx.listener(|this, _: &QuitApp, window, cx| {
                this.request_exit(window, cx);
            }))
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(to_hsla(ui.bg))
            .column_stack()
            // Mount these first so capture-phase drag events are not blocked
            // by foreground controls. They remain active for collapsed panels.
            .children(self.handles.listeners())
            .when(chrome_height > 0.0, |el| {
                el.child(self.title.clone())
            })
            // Top menu bar under the title bar (see `shell::menu_v`).
            // Shown even with native decorations,
            // where there is no client title bar above it.
            .child(self.menu_bar.clone())
            .child(
                // Four-zone body: left panel | (center | right panel) over
                // the footer strip. The primary side panels host the shell
                // explorer and local/SFTP file browser respectively.
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(show_panels && !self.layout.panel_visible(PaneZone::Left), |el| {
                        el.child(self.handles.left_edge.clone())
                    })
                    .when(show_panels && self.layout.panel_visible(PaneZone::Left), |el| {
                        el.child(
                            div()
                                .id("left-panel-zone")
                                .w(px(left_width))
                                .h_full()
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .id("left-panel-primary-slot")
                                        .h(px(left_primary_slot_height))
                                        .min_h_0()
                                        .w_full()
                                        .flex_shrink_0()
                                        .child(self.left_panel.clone()),
                                )
                                .when(left_split, |el| {
                                    el.child(self.handles.left_split.clone())
                                        .child(
                                            div()
                                                .id("left-panel-secondary-slot")
                                                .flex_1()
                                                .min_h_0()
                                                .w_full()
                                                .child(self.left_panel_secondary.clone()),
                                        )
                                }),
                        )
                        .child(self.handles.left.clone())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_row()
                                    .child(self.terminal.clone())
                                    .when(
                                        show_panels && self.layout.panel_visible(PaneZone::Right),
                                        |el| {
                                            el.child(self.handles.right.clone())
                                            .child(
                                                div()
                                                    .id("right-panel-zone")
                                                    .w(px(right_width))
                                                    .h_full()
                                                    .flex_shrink_0()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .id("right-panel-primary-slot")
                                                            .h(px(right_primary_slot_height))
                                                            .min_h_0()
                                                            .w_full()
                                                            .flex_shrink_0()
                                                            .child(self.right_panel.clone()),
                                                    )
                                                    .when(right_split, |el| {
                                                        el.child(self.handles.right_split.clone())
                                                        .child(
                                                            div()
                                                                .id("right-panel-secondary-slot")
                                                                .flex_1()
                                                                .min_h_0()
                                                                .w_full()
                                                                .child(
                                                                    self.right_panel_secondary
                                                                        .clone(),
                                                                ),
                                                        )
                                                    }),
                                            )
                                        },
                                    )
                                    .when(
                                        show_panels && !self.layout.panel_visible(PaneZone::Right),
                                        |el| {
                                            el.child(self.handles.right_edge.clone())
                                        },
                                    ),
                            )
                            .when(show_panels && self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.handles.footer.clone())
                            })
                            .when(show_panels && self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(
                                    div()
                                        .id("footer-panel-zone")
                                        .w_full()
                                        .h(px(footer_height))
                                        .flex_shrink_0()
                                        .flex()
                                        .flex_row()
                                        .child(
                                            div()
                                                .id("footer-panel-primary-slot")
                                                .w(px(footer_primary_slot_width))
                                                .h_full()
                                                .min_w_0()
                                                .flex_shrink_0()
                                                .child(self.footer_panel.clone()),
                                        )
                                        .when(footer_split, |el| {
                                            el.child(self.handles.footer_split.clone())
                                            .child(
                                                div()
                                                    .id("footer-panel-secondary-slot")
                                                    .flex_1()
                                                    .min_w_0()
                                                    .h_full()
                                                    .child(self.footer_panel_secondary.clone()),
                                            )
                                        }),
                                )
                            })
                            .when(show_panels && !self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.handles.footer_edge.clone())
                            }),
                    ),
            )
            // Full-Width Bottom Status Bar (26px)
            .when(status_visible, |el| {
                el.child(self.status.clone())
            })
            // macOS-style crisp `1px` outer window perimeter border (adapts to Dark / Light / Gold)
            .child(term_ui::shell::WindowBorderOverlay {
                visible: !self.native_decorations_active,
            });

        // Unpadded window root: the inset panel sits inside, while the resize
        // handle layer is a sibling measured from the real window edge so its
        // corners cover the transparent shadow margin too.
        // Keep the floating layers outside the clipped main content while
        // mounting them in the same content-local coordinate system.
        let content_with_floating_layers = div()
            .relative()
            .size_full()
            .child(content)
            .child(terminal_history_layer)
            .child(menu_layer_element)
            .child(panel_settings_layer_element)
            .child(floating_layer_element);
        term_ui::shell::window_root_with_inset(
            content_with_floating_layers,
            left,
            right,
            top,
            bottom,
            &ui,
        )
            .child(term_ui::shell::WindowResizeHandles {
                thin_left: show_panels && !self.layout.panel_visible(PaneZone::Left),
                thin_right: show_panels && !self.layout.panel_visible(PaneZone::Right),
                shadow_inset: WINDOW_SHADOW_INSET,
            })
            .into_any_element()
    }
}

/// Stable key for a transport, as stored in `recent.json`.
fn transport_key(kind: &term_terminal::TransportKind) -> &'static str {
    match kind {
        term_terminal::TransportKind::Tty => "local",
        term_terminal::TransportKind::Ssh => "ssh",
        term_terminal::TransportKind::Tcp => "tcp",
        term_terminal::TransportKind::Serial => "serial",
        term_terminal::TransportKind::Telnet => "telnet",
    }
}

/// Record an opened session in the stored recent list and return the updated
/// entries, newest first. Storage failures are logged and never block startup.
fn record_recent_session(
    store: &term_persist::Store,
    profile: &term_terminal::ConnectionProfile,
) -> Vec<term_persist::RecentSession> {
    let mut recent = store.load_recent().unwrap_or_else(|error| {
        log::warn!("Could not read recent sessions: {error}");
        term_persist::RecentSessions::default()
    });
    recent.record(term_persist::RecentSession {
        id: profile.id.clone(),
        name: profile.name.clone(),
        transport: transport_key(&profile.transport).to_owned(),
    });
    if let Err(error) = store.save_recent(&recent) {
        log::warn!("Could not persist recent sessions: {error}");
    }
    recent.items
}
