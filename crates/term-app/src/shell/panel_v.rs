use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px,
};
use term_i18n::i18n;
use term_theme::ThemeMode;
use term_ui::menus::{
    MENU_PANEL_BORDER, MENU_PANEL_PADDING, MenuClickHandler, MenuDropdown, MenuHoverHandler,
    MenuItem, MenuRowData, menu_panel_height_at_scale,
};
use term_ui::navigation::{tab_bar, tab_close_button, tab_item, tab_title};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::to_hsla;
use term_ui::typography::ui_text_size;

use super::panel::explorer_v::ExplorerView;
use super::panel::filer_v::FilerView;
use super::workspace::PaneZone;

/// Identifies one rendered panel instance within a zone. Index zero is the
/// original panel; index one is the secondary panel created by `Split`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelRef {
    pub zone: PaneZone,
    pub index: usize,
}

/// Application views that can be opened as tabs inside a layout panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelTab {
    Explorer,
    Files,
}

impl PanelTab {
    fn label(self) -> &'static str {
        match self {
            Self::Explorer => "panel.settings.explorer",
            Self::Files => "panel.settings.files",
        }
    }
}

/// Events emitted by a panel to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelEvent {
    Close(PanelRef),
    SettingsOpened(PanelRef),
    Split(PanelRef),
    TabSelected(PanelRef, PanelTab),
}

impl EventEmitter<PanelEvent> for PanelView {}

/// A left, right, or footer panel frame and its header.
pub struct PanelView {
    zone: PaneZone,
    index: usize,
    size: f32,
    split_pane: bool,
    settings_menu_open: bool,
    settings_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    hovered_settings_row: Option<usize>,
    settings_anim_seq: u64,
    /// Shared application views available to this panel. `tabs` determines
    /// which of them are open here and which one is currently rendered.
    explorer: Option<Entity<ExplorerView>>,
    filer: Option<Entity<FilerView>>,
    tabs: Vec<PanelTab>,
    active_tab: Option<PanelTab>,
}

fn close_settings(host: &gpui::WeakEntity<PanelView>, app: &mut App) {
    let _ = host.update(app, |this, cx| {
        this.settings_menu_open = false;
        this.hovered_settings_row = None;
        cx.notify();
    });
}

fn backdrop_close_handler(
    host: gpui::WeakEntity<PanelView>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, _, app| close_settings(&host, app)
}

impl PanelView {
    pub fn new(zone: PaneZone, size: f32) -> Self {
        Self {
            zone,
            index: 0,
            size,
            split_pane: false,
            settings_menu_open: false,
            settings_bounds: Rc::new(Cell::new(None)),
            hovered_settings_row: None,
            settings_anim_seq: 0,
            explorer: None,
            filer: None,
            tabs: Vec::new(),
            active_tab: None,
        }
    }

    pub fn new_split(zone: PaneZone, size: f32) -> Self {
        let mut panel = Self::new(zone, size);
        panel.index = 1;
        panel.split_pane = true;
        panel
    }

    /// Attach the shared application views available to this panel. Opening a
    /// tab is a separate operation so a panel can keep several tabs open.
    pub(super) fn set_content(
        &mut self,
        explorer: Entity<ExplorerView>,
        filer: Entity<FilerView>,
    ) {
        self.explorer = Some(explorer);
        self.filer = Some(filer);
    }

    /// Set the initial tabs without emitting a parent event. The first tab is
    /// active; subsequent tabs can be added through the settings menu.
    pub(super) fn set_initial_tabs(&mut self, tabs: Vec<PanelTab>) {
        self.tabs = tabs;
        self.active_tab = self.tabs.first().copied();
    }

    /// The shared file browser remains available to the parent even when the
    /// Files tab is closed or another tab is active.
    pub(super) fn filer(&self) -> Option<Entity<FilerView>> {
        self.filer.clone()
    }

    fn tab_available(&self, tab: PanelTab) -> bool {
        match tab {
            PanelTab::Explorer => self.explorer.is_some(),
            PanelTab::Files => self.filer.is_some(),
        }
    }

    /// Open or activate a tab in this panel. The parent uses the emitted event
    /// to enforce the one-open-instance-per-tab-type rule across panels.
    pub(super) fn select_tab(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        if !self.tab_available(tab) {
            return;
        }
        if !self.tabs.contains(&tab) {
            self.tabs.push(tab);
        }
        self.active_tab = Some(tab);
        cx.emit(PanelEvent::TabSelected(self.panel_ref(), tab));
        cx.notify();
    }

    /// Close a tab without destroying its shared view, so it can be reopened
    /// later with its existing state intact.
    pub(super) fn close_tab(&mut self, tab: PanelTab, cx: &mut Context<Self>) {
        let old_len = self.tabs.len();
        let was_active = self.active_tab == Some(tab);
        self.tabs.retain(|open| *open != tab);
        if was_active {
            self.active_tab = self.tabs.last().copied();
        }
        if old_len != self.tabs.len() || was_active {
            cx.notify();
        }
    }

    pub(super) fn panel_ref(&self) -> PanelRef {
        PanelRef {
            zone: self.zone,
            index: self.index,
        }
    }

    pub(super) fn set_split_pane(&mut self, split_pane: bool, cx: &mut Context<Self>) {
        if self.split_pane != split_pane {
            self.split_pane = split_pane;
            cx.notify();
        }
    }

    pub(super) fn settings_menu_open(&self) -> bool {
        self.settings_menu_open
    }

    pub(super) fn close_settings_menu(&mut self, cx: &mut Context<Self>) {
        if !self.settings_menu_open && self.hovered_settings_row.is_none() {
            return;
        }
        self.settings_menu_open = false;
        self.hovered_settings_row = None;
        cx.notify();
    }

    pub(super) fn set_size(&mut self, size: f32, cx: &mut Context<Self>) {
        if self.size != size {
            self.size = size;
            cx.notify();
        }
    }

    /// Floating settings menu for this panel. The parent mounts the returned
    /// layer above the workspace so the panel's overflow clipping cannot cut
    /// off the menu. Coordinates are content-local, like `MenuBarView`'s layer.
    pub(super) fn settings_dropdown_layer(
        &self,
        content_left: f32,
        content_top: f32,
        win_w: f32,
        win_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = term_ui::theme::Theme::get(cx).ui;
        let family = super::MainView::ui_font_family(window);
        let mono_font = family.clone();
        let panel_width = 180.0_f32;
        let (button_x, button_y, button_width, button_height) =
            if let Some(bounds) = self.settings_bounds.get() {
                (
                    f32::from(bounds.origin.x) - content_left,
                    f32::from(bounds.origin.y) - content_top,
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                )
            } else {
                // The bounds probe is populated by the settings button's first
                // paint. Use the click position as a safe fallback.
                let position = window.mouse_position();
                (
                    f32::from(position.x) - content_left,
                    f32::from(position.y) - content_top,
                    24.0,
                    24.0,
                )
            };

        let make_row = |
            action: usize,
            label: String,
            icon: Option<IconName>,
            checked: bool,
        | -> MenuRowData<usize, ()> {
            MenuRowData {
                item: MenuItem {
                    action,
                    label: label.clone(),
                    icon,
                    shortcut: "",
                    checked,
                    disabled: false,
                    submenu: None,
                },
                label: label.into(),
                raw: false,
            }
        };
        let rows: Vec<Option<MenuRowData<usize, ()>>> = vec![
            Some(make_row(
                0,
                i18n("panel.settings.split").to_owned(),
                Some(IconName::SplitRow),
                false,
            )),
            None,
            Some(make_row(
                1,
                i18n(PanelTab::Explorer.label()).to_owned(),
                None,
                self.tabs.contains(&PanelTab::Explorer),
            )),
            Some(make_row(
                2,
                i18n(PanelTab::Files.label()).to_owned(),
                None,
                self.tabs.contains(&PanelTab::Files),
            )),
        ];
        let height = menu_panel_height_at_scale(3, 1, window.scale_factor())
            .min((win_h - 8.0).max(80.0));
        let top = (button_y + button_height + 4.0)
            .clamp(4.0, (win_h - height - 4.0).max(4.0));
        // Right-align the floating panel with the settings button, then keep
        // it inside the usable window rather than letting it cover the chrome.
        let left = (button_x + button_width - panel_width)
            .clamp(4.0, (win_w - panel_width - 4.0).max(4.0));
        let (panel_id, scroll_id) = match self.zone {
            PaneZone::Left => ("left-panel-settings-dropdown", "left-panel-settings-scroll"),
            PaneZone::Right => (
                "right-panel-settings-dropdown",
                "right-panel-settings-scroll",
            ),
            PaneZone::Footer => (
                "footer-panel-settings-dropdown",
                "footer-panel-settings-scroll",
            ),
        };

        let host = cx.weak_entity();
        let on_hover: MenuHoverHandler<usize, ()> =
            Rc::new(move |code, _, _, _, entered, _, app| {
                let _ = host.update(app, |this, cx| {
                    let next = if entered {
                        Some(code)
                    } else if this.hovered_settings_row == Some(code) {
                        None
                    } else {
                        this.hovered_settings_row
                    };
                    if this.hovered_settings_row != next {
                        this.hovered_settings_row = next;
                        cx.notify();
                    }
                });
            });
        let host = cx.weak_entity();
        let panel_ref = self.panel_ref();
        let on_click: MenuClickHandler<usize, ()> =
            Rc::new(move |code, _, _, _, _, app| {
                let _ = host.update(app, |this, cx| {
                    this.settings_menu_open = false;
                    this.hovered_settings_row = None;
                    match code {
                        0 => cx.emit(PanelEvent::Split(panel_ref)),
                        1 => this.select_tab(PanelTab::Explorer, cx),
                        2 => this.select_tab(PanelTab::Files, cx),
                        _ => {}
                    }
                    cx.notify();
                });
            });

        let dropdown = MenuDropdown {
            panel_id,
            scroll_id,
            id_prefix: "panel-settings-item",
            rows,
            top,
            left,
            width: panel_width,
            height,
            start_y: top + MENU_PANEL_PADDING + MENU_PANEL_BORDER,
            hovered: self.hovered_settings_row,
            open_submenu: None,
            hover_bg: to_hsla(ui.menu_hover),
            mono_font,
            anim_seq: self.settings_anim_seq,
            on_hover,
            on_click,
            submenu: None,
        };

        div()
            .id("panel-settings-backdrop")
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

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme_mode, ui) = {
            let theme = term_ui::theme::Theme::get(cx);
            (theme.mode, theme.ui)
        };
        let header_height = term_theme::Theme::for_mode(theme_mode).metrics.pane_title_height;
        let zone = self.zone;
        let panel_ref = self.panel_ref();
        let size = self.size;
        let split_pane = self.split_pane;
        let explorer = self.explorer.clone();
        let filer = self.filer.clone();
        let tabs = self.tabs.clone();
        let active_tab = self.active_tab;
        let tab_prefix = match zone {
            PaneZone::Left => "left-panel",
            PaneZone::Right => "right-panel",
            PaneZone::Footer => "footer-panel",
        };
        let tab_items: Vec<gpui::AnyElement> = tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let tab = *tab;
                let selected = active_tab == Some(tab);
                let tab_id = SharedString::from(format!("{tab_prefix}-tab-{index}"));
                let close_id = SharedString::from(format!("{tab_prefix}-tab-close-{index}"));
                tab_item(
                    tab_id,
                    selected,
                    to_hsla(ui.session_tab_active_bg),
                    to_hsla(ui.tab_bar_bg),
                )
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .px(px(7.0))
                .gap(px(5.0))
                .border_r_1()
                .border_color(to_hsla(ui.line))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select_tab(tab, cx);
                }))
                .child(
                    tab_title(
                        i18n(tab.label()).to_owned(),
                        selected,
                        to_hsla(ui.ink),
                        to_hsla(ui.session_tab_ink),
                        ui_text_size(11.0),
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    tab_close_button(
                        close_id,
                        i18n("panel.tab.close").to_owned(),
                        cx,
                        18.0,
                        12.5,
                    )
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.close_tab(tab, cx);
                    })),
                )
                .into_any_element()
            })
            .collect();
        let tab_strip: gpui::AnyElement = if tabs.is_empty() {
            div().into_any_element()
        } else {
            tab_bar(
                SharedString::from(format!("{tab_prefix}-tabs")),
                header_height,
                to_hsla(ui.tab_bar_bg),
                Some(to_hsla(ui.line)),
            )
            .children(tab_items)
            .into_any_element()
        };
        let active_explorer = if active_tab == Some(PanelTab::Explorer) {
            explorer
        } else {
            None
        };
        let active_filer = if active_tab == Some(PanelTab::Files) {
            filer
        } else {
            None
        };
        let host = cx.weak_entity();
        let settings_host = cx.weak_entity();
        let settings_probe = self.settings_bounds.clone();
        let settings_open = self.settings_menu_open;
        let (panel_id, header_id, settings_id, close_id) = match zone {
            PaneZone::Left => (
                "left-panel",
                "left-panel-header",
                "left-pane-settings",
                "left-pane-close",
            ),
            PaneZone::Right => (
                "right-panel",
                "right-panel-header",
                "right-pane-settings",
                "right-pane-close",
            ),
            PaneZone::Footer => (
                "footer-panel",
                "footer-panel-header",
                "footer-pane-settings",
                "footer-pane-close",
            ),
        };
        // Keep primary and split-pane element IDs distinct while both are visible.
        let panel_id = (panel_id, self.index);
        let header_id = (header_id, self.index);
        let settings_id = (settings_id, self.index);
        let close_id = (close_id, self.index);
        let header_bg = if theme_mode == ThemeMode::Light {
            ui.panel_2
        } else {
            ui.panel
        };
        let header = div()
            .id(header_id)
            .h(px(header_height))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .pr(px(4.0))
            .bg(to_hsla(header_bg))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .child(div().flex_1().min_w_0().child(tab_strip))
            .child(
                div()
                    .id(settings_id)
                    .relative()
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if settings_open {
                        to_hsla(ui.active)
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .on_click(move |_, _window, app| {
                        let _ = settings_host.update(app, |this, cx| {
                            this.settings_menu_open = !this.settings_menu_open;
                            this.hovered_settings_row = None;
                            if this.settings_menu_open {
                                this.settings_anim_seq = this.settings_anim_seq.wrapping_add(1);
                                cx.emit(PanelEvent::SettingsOpened(panel_ref));
                            }
                            cx.notify();
                        });
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| settings_probe.set(Some(bounds)),
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(tinted_icon(IconName::Settings, 14.0, to_hsla(ui.muted))),
            )
            .child(
                div()
                    .id(close_id)
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        move |_event, _window, app| {
                            let _ = host.update(app, |this, cx| {
                                this.settings_menu_open = false;
                                this.hovered_settings_row = None;
                                cx.emit(PanelEvent::Close(panel_ref));
                            });
                        },
                    )
                    .child(tinted_icon(IconName::Close, 14.0, to_hsla(ui.muted))),
            );

        div()
            .id(panel_id)
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .relative()
            .bg(to_hsla(ui.panel))
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .when_some(active_explorer, |el, explorer| el.child(explorer))
                    .when_some(active_filer, |el, filer| el.child(filer)),
            )
            .when(split_pane, |el| {
                el.w_full().h_full()
            })
            .when(!split_pane && zone == PaneZone::Footer, |el| {
                el.w_full().h(px(size))
            })
            .when(!split_pane && zone != PaneZone::Footer, |el| {
                el.w(px(size)).h_full()
            })
    }
}
