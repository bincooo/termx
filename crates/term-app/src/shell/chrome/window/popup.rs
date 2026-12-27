//! 原生弹出窗口的 GPUI 渲染：顶部菜单与工作台弹层。

use super::*;

impl Render for NativeTopMenuWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let inset = term_ui::METRO_COMPACT_SHADOW_INSET;
        set_shadow_input_region(window, inset, inset, inset, inset);
        let Some(wb) = self.workbench.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let state = wb.read(cx);
        if state.menu_state.open_menu != Some(self.menu)
            || state.menu_state.menu_anim_seq != self.generation
            || self.submenu.is_some_and(|(id, generation)| {
                state.menu_state.open_submenu.map(|v| v.0) != Some(id)
                    || state.menu_state.native_submenu_generation != generation
            })
        {
            window.remove_window();
            return div().into_any_element();
        }
        wb.update(cx, |wb, wcx| {
            let ui = &wb.theme.ui;
            let rows = self.submenu.map_or_else(
                || wb.build_top_menu_rows(self.menu, &*wcx),
                |(id, _)| wb.build_submenu_rows(id, &*wcx),
            );
            let session_main = self.menu == TopMenu::Session && self.submenu.is_none();
            let mut cursor = MENU_PANEL_PADDING + 1.0;
            let elements: Vec<AnyElement> = rows
                .into_iter()
                .map(|row| match row {
                    TopMenuRow::Separator => {
                        cursor += MENU_SEPARATOR_HEIGHT;
                        MenuSeparator::new(ui).into_any_element()
                    }
                    TopMenuRow::Item {
                        code,
                        icon,
                        checked,
                        label,
                        shortcut,
                        submenu,
                        disabled,
                    } => {
                        let y = cursor;
                        cursor += MENU_ROW_HEIGHT;
                        wb.render_menu_row_element(
                            if session_main {
                                "session-menu-item"
                            } else if self.submenu.is_none() {
                                "top-menu-item"
                            } else {
                                "native-top-submenu-item"
                            },
                            code,
                            icon,
                            checked,
                            label,
                            shortcut,
                            submenu,
                            y,
                            0.0,
                            disabled,
                            Some(self.parent_window),
                            wcx,
                        )
                        .into_any_element()
                    }
                })
                .collect();
            let panel = native_menu_panel("native-top-menu", ui, window).child(
                term_ui::MenuScrollContent::new("native-top-menu-scroll").children(elements),
            );
            if self.submenu.is_some() {
                div()
                    .size_full()
                    // Start the transparent surface at the parent row's right edge:
                    // the left inset shows the fade without stealing the parent's input.
                    .p(px(term_ui::METRO_COMPACT_SHADOW_INSET))
                    .child(panel.shadow(term_ui::create_compact_menu_shadow(ui)))
                    .into_any_element()
            } else {
                div()
                    .id("native-top-shadow-surface")
                    .on_mouse_down(
                        MouseButton::Left,
                        dismiss_compact_shadow_click(self.parent_window, self.generation),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        dismiss_compact_shadow_click(self.parent_window, self.generation),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        dismiss_compact_shadow_click(self.parent_window, self.generation),
                    )
                    .size_full()
                    .p(px(term_ui::METRO_COMPACT_SHADOW_INSET))
                    .child(panel.shadow(term_ui::create_compact_menu_shadow(ui)))
                    .into_any_element()
            }
        })
    }
}

impl WorkbenchNativePopupWindow {
    fn render_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(workbench) = self.workbench.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        if workbench.read(cx).active_popover != Some(self.kind)
            || workbench.read(cx).menu_state.menu_anim_seq != self.generation
        {
            window.remove_window();
            return div().into_any_element();
        }
        match self.kind {
            FloatingPopover::WindowMenu(idx) => self.window_menu_panel(idx, &workbench, window, cx),
            FloatingPopover::TerminalMore => self.terminal_more_panel(&workbench, window, cx),
            FloatingPopover::FilerMore | FloatingPopover::FilerBlankContext => {
                self.filer_more_panel(&workbench, window, cx)
            }
            FloatingPopover::ExplorerContext => self.explorer_context_panel(&workbench, window, cx),
            FloatingPopover::TerminalTextContext => {
                self.terminal_text_panel(&workbench, window, cx)
            }
            FloatingPopover::SessionListContext => self.session_list_panel(&workbench, window, cx),
            FloatingPopover::TerminalTabContext => self.terminal_tab_panel(&workbench, window, cx),
            FloatingPopover::PaneSettings(zone, pane_idx) => {
                self.pane_settings_panel(zone, pane_idx, &workbench, window, cx)
            }
            FloatingPopover::MonitorProcessContext => {
                self.monitor_process_panel(&workbench, window, cx)
            }
            FloatingPopover::FilerRowContext => self.filer_row_panel(&workbench, window, cx),
            _ => self.select_panel(&workbench, window, cx),
        }
    }

    fn window_menu_panel(
        &self,
        idx: usize,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let ui = &wb.theme.ui;
            let items = wb.window_menu_items(idx);
            native_menu_panel("native-window-menu", ui, window)
                .children(items.into_iter().map(|item| {
                    let (_, action, enabled, _) = item;
                    let row =
                        window_menu_row("native-window-item", idx, item, ui).when(enabled, |el| {
                            el.on_click(wcx.listener(move |_, _, _, cx| {
                                cx.defer(defer_popover_action(
                                    parent_window,
                                    generation,
                                    FloatingPopover::WindowMenu(idx),
                                    move |wb, window, cx| {
                                        if idx >= wb.windows.len() {
                                            return;
                                        }
                                        wb.close_popovers();
                                        wb.run_window_menu_action(idx, action, window, cx);
                                        cx.notify();
                                    },
                                ));
                            }))
                        });
                    menu_entry(action == 2 || action == 4, row, ui)
                }))
                .into_any_element()
        })
    }

    fn terminal_more_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let ui = &wb.theme.ui;
            native_menu_panel("native-terminal-more", ui, window)
                .children(wb.terminal_more_items().into_iter().map(
                    |(action, icon, label, hint)| {
                        let row = MenuRow::new(
                            ("native-terminal-more-item", action),
                            gpui::transparent_black(),
                        )
                        .gap(px(8.0))
                        .pr(px(10.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(to_hsla(ui.menu_hover)))
                        .child(
                            div()
                                .w(px(14.0))
                                .flex_shrink_0()
                                .when_some(icon, |el, icon| {
                                    el.child(create_icon(icon, 14.0, to_hsla(ui.muted)))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_size(term_ui::ui_text_size(12.0))
                                .text_color(to_hsla(ui.ink))
                                .child(i18n(label)),
                        )
                        .child(
                            div()
                                .text_size(term_ui::ui_text_size(11.0))
                                .text_color(to_hsla(ui.muted))
                                .child(hint),
                        )
                        .on_click(wcx.listener(move |_, _, _, cx| {
                            cx.defer(defer_popover_action(
                                parent_window,
                                generation,
                                FloatingPopover::TerminalMore,
                                move |wb, window, cx| {
                                    // Closing may find nothing to close; the popup still goes.
                                    if action == 2 || action == 4 {
                                        wb.close_popovers();
                                    }
                                    wb.run_terminal_more_action(action, window, cx);
                                    cx.notify();
                                },
                            ));
                        }));
                        menu_entry(action == 2 || action == 4, row, ui)
                    },
                ))
                .into_any_element()
        })
    }

    fn filer_more_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = self.kind;
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let ui = &wb.theme.ui;
            let rows = wb.filer_more_menu_rows(&*wcx);
            let panel = wb.files_panel.clone();
            let id = if kind == FloatingPopover::FilerMore {
                "native-filer-more"
            } else {
                "native-filer-blank"
            };
            native_menu_panel(id, ui, window)
                .children(rows.into_iter().map(|row_def| {
                    let FilerMenuRow {
                        action,
                        id,
                        icon,
                        label,
                        hint,
                        enabled,
                        separator_before,
                    } = row_def;
                    let panel = panel.clone();
                    let row =
                        filer_menu_row(id, icon, label, hint, enabled, ui).when(enabled, |el| {
                            el.on_click(wcx.listener(move |_, _, _, cx| {
                                cx.defer(defer_filer_panel_action(
                                    parent_window,
                                    generation,
                                    kind,
                                    panel.clone(),
                                    move |panel, window, pcx| {
                                        panel.handle_filer_more_action(action, window, pcx);
                                    },
                                ));
                            }))
                        });
                    menu_entry(separator_before, row, ui)
                }))
                .into_any_element()
        })
    }

    fn explorer_context_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let Some(target) = wb.explorer_panel.read(&*wcx).context_target().cloned() else {
                return div().into_any_element();
            };
            let ui = wb.theme.ui;
            let favorite = match &target {
                ExplorerTarget::Profile(id) => {
                    wb.explorer_panel.read(&*wcx).profile_is_favorite(id)
                }
                ExplorerTarget::Folder(_) => false,
            };
            let items = term_explorer::context_menu_rows(&target, favorite);
            native_menu_panel("native-explorer-context", &ui, window)
                .children(items.into_iter().map(|(icon, label, action)| {
                    if let Some(icon) = icon {
                        let target = target.clone();
                        MenuRow::new(
                            ("native-explorer-item", action as usize),
                            gpui::transparent_black(),
                        )
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(to_hsla(ui.menu_hover)))
                        .text_size(term_ui::ui_text_size(11.5))
                        .text_color(to_hsla(ui.ink))
                        .child(create_icon(icon, 14.0, to_hsla(ui.muted)))
                        .child(i18n(label))
                        .on_click(wcx.listener(move |_, _, _, cx| {
                            let target = target.clone();
                            cx.defer(defer_popover_action(
                                parent_window,
                                generation,
                                FloatingPopover::ExplorerContext,
                                move |wb, window, cx| {
                                    let panel = wb.explorer_panel.clone();
                                    window.defer(cx, move |window, app| {
                                        panel.update(app, |panel, pcx| {
                                            panel.handle_menu_action(target, action, window, pcx);
                                        });
                                    });
                                },
                            ));
                        }))
                        .into_any_element()
                    } else {
                        MenuSeparator::new(&ui).into_any_element()
                    }
                }))
                .into_any_element()
        })
    }

    fn terminal_text_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let Some(tab) = wb
                .terminal_context_target
                .as_ref()
                .and_then(|id| wb.tabs.iter().find(|tab| &tab.id == id))
            else {
                return div().into_any_element();
            };
            let view = tab.primary_view.read(wcx);
            let selected = view.has_selection();
            let has_line = view.context_line.is_some();
            let ui = &wb.theme.ui;
            native_menu_panel("native-terminal-text-context", ui, window)
                .child(
                    term_ui::MenuScrollContent::new("native-terminal-text-scroll").children(
                        terminal_text_menu_entries(
                            "native-terminal-text-item",
                            selected,
                            has_line,
                            ui,
                            |action| {
                                wcx.listener(move |_, _, _, cx| {
                                    cx.defer(defer_popover_action(
                                        parent_window,
                                        generation,
                                        FloatingPopover::TerminalTextContext,
                                        move |wb, window, cx| {
                                            wb.handle_terminal_text_context_action(
                                                action, window, cx,
                                            );
                                        },
                                    ));
                                })
                            },
                        ),
                    ),
                )
                .into_any_element()
        })
    }

    fn session_list_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let Some(target) = wb
                .session_panel
                .read(&*wcx)
                .context_target()
                .map(str::to_owned)
            else {
                return div().into_any_element();
            };
            if !wb.tabs.iter().any(|tab| tab.id == target) {
                return div().into_any_element();
            }
            let ui = wb.theme.ui;
            let rows = term_session::context_menu_rows();
            native_menu_panel("native-session-list", &ui, window)
                .children(
                    rows.into_iter()
                        .map(|(action, icon, label, hint, separator_before)| {
                            let target = target.clone();
                            let row = tab_menu_row(
                                ("native-session-item", action),
                                icon,
                                label,
                                hint,
                                true,
                                &ui,
                            )
                            .on_click(wcx.listener(
                                move |_, _, _, cx| {
                                    let target = target.clone();
                                    cx.defer(defer_popover_action(
                                        parent_window,
                                        generation,
                                        FloatingPopover::SessionListContext,
                                        move |wb, window, cx| {
                                            let panel = wb.session_panel.clone();
                                            window.defer(cx, move |window, app| {
                                                panel.update(app, |panel, pcx| {
                                                    panel.handle_menu_action(
                                                        &target, action, window, pcx,
                                                    );
                                                });
                                            });
                                        },
                                    ));
                                },
                            ));
                            menu_entry(separator_before, row, &ui)
                        }),
                )
                .into_any_element()
        })
    }

    fn terminal_tab_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let Some(target) = wb.terminal_context_target.as_ref() else {
                return div().into_any_element();
            };
            let Some(tab) = wb.tabs.iter().find(|tab| &tab.id == target) else {
                return div().into_any_element();
            };
            let can_move = wb
                .terminal_split
                .as_ref()
                .and_then(|tree| tree.group(target))
                .unwrap_or_default()
                .len()
                > 1;
            let can_restore = tab.title != tab.default_title;
            let ui = &wb.theme.ui;
            native_menu_panel("native-tab-context", ui, window)
                .children(terminal_tab_menu_entries(
                    "native-tab-item",
                    can_restore,
                    can_move,
                    ui,
                    |action| {
                        wcx.listener(move |_, _, _, cx| {
                            cx.defer(defer_popover_action(
                                parent_window,
                                generation,
                                FloatingPopover::TerminalTabContext,
                                move |wb, window, cx| {
                                    wb.handle_terminal_tab_context_action(action, window, cx);
                                },
                            ));
                        })
                    },
                ))
                .into_any_element()
        })
    }

    fn pane_settings_panel(
        &self,
        zone: DockZone,
        pane_idx: usize,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        workbench.update(cx, |wb, wcx| {
            let ui = &wb.theme.ui;
            let can_split = wb.can_split_pane(zone, pane_idx);
            let tabs = wb.pane_open_tabs(zone, pane_idx);
            native_menu_panel("native-pane-settings", ui, window)
                .child(
                    pane_split_row("native-pane-split", can_split, ui).when(can_split, |el| {
                        el.on_click(wcx.listener(move |wb, _, _, cx| {
                            wb.split_pane_from_menu(zone, pane_idx, cx);
                        }))
                    }),
                )
                .child(MenuSeparator::new(ui))
                .children(wb.panel_registry.switcher().into_iter().enumerate().map(
                    |(i, plugin)| {
                        let view = plugin.view();
                        let checked = tabs.contains(&view);
                        pane_switch_row(
                            ("native-pane-view", i),
                            checked,
                            wb.panel_registry.label(view).into(),
                            ui,
                        )
                        .on_click(wcx.listener(move |wb, _, _, cx| {
                            wb.close_popovers();
                            wb.select_dock_view(zone, pane_idx, view, cx);
                            cx.notify();
                        }))
                    },
                ))
                .into_any_element()
        })
    }

    fn monitor_process_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let ui = wb.theme.ui;
            let rows = term_monitor::context_menu_rows();
            let target = wb.monitor_panel.read(&*wcx).process_target().cloned();
            native_menu_panel("native-monitor-process-menu", &ui, window)
                .children(
                    rows.into_iter()
                        .enumerate()
                        .map(|(i, (icon, label, hint, action))| {
                            menu_entry(
                                i == 2,
                                filer_menu_row(
                                    match i {
                                        0 => "native-monitor-stop",
                                        1 => "native-monitor-kill",
                                        2 => "native-monitor-copy-pid",
                                        3 => "native-monitor-copy-name",
                                        _ => "native-monitor-copy-command",
                                    },
                                    icon,
                                    label,
                                    hint,
                                    action.permitted(target.as_ref()),
                                    &ui,
                                )
                                .on_click(wcx.listener(
                                    move |_, _, _, cx| {
                                        cx.defer(defer_popover_action(
                                            parent_window,
                                            generation,
                                            FloatingPopover::MonitorProcessContext,
                                            move |wb, window, cx| {
                                                wb.monitor_process_action(action, window, cx);
                                            },
                                        ));
                                    },
                                )),
                                &ui,
                            )
                        }),
                )
                .into_any_element()
        })
    }

    fn filer_row_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let parent_window = self.parent_window;
        let generation = self.generation;
        workbench.update(cx, |wb, wcx| {
            let valid = wb.files_row_context_valid(&*wcx);
            if !valid {
                wb.close_popovers();
                wcx.notify();
                return div().into_any_element();
            }
            let ui = &wb.theme.ui;
            let rows = wb.files_row_context_menu_rows(&*wcx);
            let panel = wb.files_panel.clone();
            native_menu_panel("native-filer-row-menu", ui, window)
                .children(rows.into_iter().map(
                    |FilerMenuRow {
                         action,
                         id: _,
                         icon,
                         label,
                         hint,
                         enabled,
                         separator_before,
                     }| {
                        let panel = panel.clone();
                        let row = filer_context_row(
                            ("native-filer-context-item", action),
                            icon,
                            i18n(label),
                            hint,
                            enabled,
                            ui,
                        )
                        .when(enabled, |el| {
                            el.on_click(wcx.listener(move |_, _, _, cx| {
                                cx.defer(defer_filer_panel_action(
                                    parent_window,
                                    generation,
                                    FloatingPopover::FilerRowContext,
                                    panel.clone(),
                                    move |panel, window, pcx| {
                                        panel.handle_filer_row_context_action(action, window, pcx);
                                    },
                                ));
                            }))
                        });
                        menu_entry(separator_before, row, ui)
                    },
                ))
                .into_any_element()
        })
    }

    fn select_panel(
        &self,
        workbench: &Entity<Workbench>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (ui, rows) = workbench.update(cx, |wb, wcx| {
            let ui = wb.theme.ui;
            let rows: Vec<AnyElement> = match self.kind {
                FloatingPopover::SenderTarget => wb
                    .sender_panel
                    .read(&*wcx)
                    .target_options()
                    .into_iter()
                    .enumerate()
                    .map(|(i, (mode, selected, label))| {
                        select_option(("native-sender-target", i), &ui, selected)
                            .on_click(wcx.listener(move |wb, _, _, cx| {
                                wb.sender_panel
                                    .update(cx, |panel, pcx| panel.set_target_mode(mode, pcx));
                                wb.close_popovers();
                                cx.notify();
                            }))
                            .child(select_value(i18n(label)))
                            .into_any_element()
                    })
                    .collect(),
                FloatingPopover::MonitorInterval => {
                    let current = wb.monitor_interval(&*wcx);
                    [1u64, 2, 5]
                        .into_iter()
                        .enumerate()
                        .map(|(i, secs)| {
                            select_option(
                                ("native-monitor-interval", i),
                                &ui,
                                current == secs,
                            )
                            .on_click(wcx.listener(move |wb, _, _, cx| {
                                wb.set_monitor_interval(secs, cx);
                                wb.close_popovers();
                                cx.notify();
                            }))
                            .child(select_value(i18n_args(
                                "{secs} s",
                                &[("secs", &secs.to_string())],
                            )))
                            .into_any_element()
                        })
                        .collect()
                }
                _ => Vec::new(),
            };
            (ui, rows)
        });
        let overflow = select_menu_height_at_scale(rows.len(), window.scale_factor())
            > f32::from(window.viewport_size().height) + 0.5;
        SelectMenu::new("workbench-native-select", &ui)
            .size_full()
            .font_family(Workbench::ui_font_family(window))
            .scroll_rows(
                "workbench-select-list",
                rows,
                &self.select_scroll,
                overflow,
            )
            .into_any_element()
    }
}

impl Render for WorkbenchNativePopupWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_context = is_context_popup(self.kind);
        if is_context {
            let inset = term_ui::METRO_COMPACT_SHADOW_INSET;
            set_shadow_input_region(window, inset, inset, inset, inset);
        }
        let ui = self.workbench.upgrade().and_then(|wb| {
            let state = wb.read(cx);
            (state.active_popover == Some(self.kind)
                && state.menu_state.menu_anim_seq == self.generation)
                .then_some(state.theme.ui)
        });
        let panel = self.render_panel(window, cx);
        if let Some(ui) = ui.filter(|_| is_context) {
            div()
                .id("native-context-shadow-surface")
                .on_mouse_down(
                    MouseButton::Left,
                    dismiss_compact_shadow_click(self.parent_window, self.generation),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    dismiss_compact_shadow_click(self.parent_window, self.generation),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    dismiss_compact_shadow_click(self.parent_window, self.generation),
                )
                .size_full()
                .p(px(term_ui::METRO_COMPACT_SHADOW_INSET))
                .child(
                    div()
                        .size_full()
                        .shadow(term_ui::create_compact_popup_shadow(&ui))
                        .child(panel),
                )
                .into_any_element()
        } else {
            panel
        }
    }
}
