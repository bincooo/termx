//! 对话框窗口的渲染辅助：数字输入、命令面板、滚动条与弹层。

use super::*;

impl MetroDialogWindow {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::shell) fn render_dialog_number_input(
        &self,
        focus: CaretFocus,
        id_base: &'static str,
        width_px: f32,
        height_px: f32,
        value_text: String,
        unit_suffix: Option<&'static str>,
        at_min: bool,
        at_max: bool,
        ui: &UiTokens,
        on_step: impl Fn(&mut Workbench, i32, &mut Context<Workbench>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl gpui::IntoElement {
        let on_step = Rc::new(on_step);
        let wb = self.workbench.read(cx);
        let field_focused = wb.field_focused(focus, ActiveTextInput::NumberField(id_base));
        let draft = wb.number_snapshot(id_base, value_text);
        let selection = draft.selection();
        let value_selected = (!selection.is_empty()).then_some((selection.start, selection.end));
        let caret_visible =
            wb.caret_paintable(focus, ActiveTextInput::NumberField(id_base), value_selected);
        let dark = wb.layout.theme_mode == MetroThemeMode::Dark;
        let viewport = wb.number_viewport(ActiveTextInput::NumberField(id_base));
        #[cfg(test)]
        let overlay = (id_base == "pref-scrollback").then(|| {
            settings_button_probe(self.scrollback_number_bounds.clone()).into_any_element()
        });
        #[cfg(not(test))]
        let overlay: Option<gpui::AnyElement> = None;
        let dialog = cx.entity();
        let press_dialog = dialog.clone();
        let step_dialog = dialog.clone();
        let wheel_dialog = dialog;
        let wheel_step = on_step.clone();
        let wb_entity = self.workbench.clone();
        let wb_drag = wb_entity.clone();
        let wb_up = wb_entity.clone();
        let focus_down = self.focus_handle.clone();
        draft
            .theme(ui, dark)
            .id_base(format!("dlg-{id_base}"))
            .value_id(format!(
                "input-selection-{:?}-0",
                ActiveTextInput::NumberField(id_base)
            ))
            .viewport(viewport)
            .size(width_px, height_px)
            .focused(field_focused)
            .window_active(focus.window_active)
            .caret_visible(caret_visible)
            .limits(at_min, at_max)
            .unit_suffix(unit_suffix)
            .overlay(overlay)
            .on_down(move |pos, ev, window, app| {
                window.focus(&focus_down, app);
                wb_entity.update(app, |this, cx| {
                    let previous = this.active_input == ActiveTextInput::NumberField(id_base);
                    this.start_number_edit(id_base, cx);
                    if let Some(draft) = this.number_fields.get_mut(id_base) {
                        let cursor = pos.min(draft.text().len());
                        if ev.click_count >= 2 {
                            let len = draft.text().len();
                            draft.set_selection(0, len);
                        } else {
                            if !ev.modifiers.shift || !previous {
                                draft.set_anchor(cursor);
                            }
                            draft.set_cursor(cursor);
                        }
                    }
                    this.edit_dragging = ev.click_count < 2;
                    this.reset_caret();
                    cx.notify();
                });
            })
            .on_drag(move |pos, app| {
                wb_drag.update(app, |this, cx| {
                    if this.edit_dragging
                        && this.active_input == ActiveTextInput::NumberField(id_base)
                        && let Some(draft) = this.number_fields.get_mut(id_base)
                    {
                        draft.set_cursor(pos.min(draft.text().len()));
                        this.reset_caret();
                        cx.notify();
                    }
                });
            })
            .on_up(move |app| {
                wb_up.update(app, |this, _| this.edit_dragging = false);
            })
            .on_press(move |window, app| {
                press_dialog.update(app, |this, dcx| {
                    window.focus(&this.focus_handle, dcx);
                    this.workbench.update(dcx, |wb, wcx| {
                        wb.start_number_edit(id_base, wcx);
                        wcx.notify();
                    });
                });
            })
            .on_step(move |up, shift, window, app| {
                let mult = if shift { 10 } else { 1 };
                let delta = if up { mult } else { -mult };
                let cb = on_step.clone();
                step_dialog.update(app, |this, dcx| {
                    window.focus(&this.focus_handle, dcx);
                    this.workbench.update(dcx, |wb, wcx| {
                        wb.commit_number_edit(wcx);
                        cb(wb, delta, wcx);
                        wb.start_number_edit(id_base, wcx);
                    });
                });
            })
            .on_wheel(move |raw_y, shift, window, app| {
                let mut handled = false;
                wheel_dialog.update(app, |this, dcx| {
                    if this.workbench.read(dcx).active_input
                        != ActiveTextInput::NumberField(id_base)
                        || !this.focus_handle.is_focused(window)
                        || !window.is_window_active()
                    {
                        return;
                    }
                    handled = true;
                    if raw_y.abs() >= 0.05 {
                        let mult = if shift { 10 } else { 1 };
                        let delta = if raw_y > 0.0 { mult } else { -mult };
                        let cb = wheel_step.clone();
                        this.workbench.update(dcx, |wb, wcx| {
                            wb.commit_number_edit(wcx);
                            cb(wb, delta, wcx);
                            wb.start_number_edit(id_base, wcx);
                        });
                    }
                });
                handled
            })
    }

    pub(in crate::shell) fn render_command_palette_body(
        &self,
        focus: CaretFocus,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let wb = self.workbench.read(cx);
        let ui = wb.theme.ui;
        let query_raw = wb.palette_query.clone();
        let q = query_raw.to_lowercase();
        let is_search_focused = wb.field_focused(focus, ActiveTextInput::PaletteSearch);
        let commands = Self::palette_commands(wb, &*cx);

        Dialog::new(&ui)
            .scroll("dlg-palette-scroll")
                            .track_scroll(&self.scroll_handle)
                            .on_scroll(cx.listener(|_, _: &ScrollEvent, _, cx| cx.notify()))
                            .gap(px(4.0))
                            .child(
                                form_field_surface(
                                    div()
                                        .id("palette-search-input")
                                        .relative()
                                        .when(is_search_focused, |el| {
                                            el.child(ime::anchor(
                                                cx.entity(),
                                                self.focus_handle.clone(),
                                            ))
                                        })
                                        .h(px(METRO_COMPACT_FORM_HEIGHT))
                                        .flex_shrink_0()
                                        .px(px(8.0)),
                                    &ui,
                                    is_search_focused,
                                )
                                .cursor_text()
                                .flex()
                                .items_center()
                                .text_size(term_ui::ui_text_size(12.0))
                                .text_color(to_hsla(ui.ink))
                                .on_click(cx.listener(|this, _, window, dcx| {
                                    window.focus(&this.focus_handle, dcx);
                                    this.workbench.update(dcx, |wb, wcx| {
                                        wb.commit_number_edit(wcx);
                                        wb.active_input = ActiveTextInput::PaletteSearch;
                                        wb.palette_query.move_to_end();
                                        wb.palette_query.clear_marked();
                                        wb.reset_caret();
                                        wcx.notify();
                                    });
                                }))
                                .child(div().mr(px(METRO_INPUT_ICON_GAP)).child(create_icon(
                                    IconName::Search,
                                    14.0,
                                    to_hsla(ui.muted),
                                )))
                                .child(wb.text_field(
                                    focus,
                                    ActiveTextInput::PaletteSearch,
                                    query_raw.clone(),
                                    if query_raw.is_empty() && !is_search_focused {
                                        "输入命令名称检索…".to_string()
                                    } else {
                                        query_raw.clone()
                                    },
                                    0,
                                    self.workbench.clone(),
                                    self.focus_handle.clone(),
                                )),
                            )
                            .children(
                                commands
                                    .into_iter()
                                    .filter(|command| {
                                        q.is_empty() || command.keywords.to_lowercase().contains(&q)
                                    })
                                    .map(|command| {
                                        let title = command.title;
                                        let shortcut = command.shortcut;
                                        let code = command.code;
                                        let disabled = command.disabled;
                                        div()
                                            .id(("pal-item", usize::from(code)))
                                            .h(px(25.0))
                                            .flex_shrink_0()
                                            .px(px(8.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .hover(move |s| s.bg(to_hsla(ui.menu_hover)))
                                            .when(disabled, |el| el.opacity(0.5))
                                            .when(!disabled, |el| el.cursor_pointer())
                                            .on_click(cx.listener(move |this, _, window, dcx| {
                                                if !disabled {
                                                    this.run_palette_command(code, window, dcx);
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .text_size(term_ui::ui_text_size(12.0))
                                                    .text_color(to_hsla(ui.ink))
                                                    .child(title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(term_ui::ui_text_size(11.0))
                                                    .text_color(to_hsla(ui.muted))
                                                    .child(shortcut),
                                            )
                                    }))
                    .scrollbar(self.render_dialog_scrollbar(&ui, cx))
            .footer(
                DialogFooter::new(&ui).child(
                    Button::secondary("palette-close", &ui)
                        .on_click(cx.listener(|this, _, window, dcx| this.close_self(window, dcx)))
                        .child(i18n("Close")),
                ),
            )
    }

    /// Close every dropdown owned by this dialog, including the session shell /
    /// folder popup. Returns whether any was open so callers can skip a redraw.
    pub(super) fn close_dialog_select_popups(&mut self) -> bool {
        let mut changed = self.session_popup.take().is_some();
        for open in [
            &mut self.agent_sound_select_open,
            &mut self.terminal_colors_select_open,
            &mut self.tunnel_session_select_open,
            &mut self.auth_method_select_open,
            &mut self.proxy_kind_select_open,
            &mut self.jump_profile_select_open,
            &mut self.jump_auth_select_open,
        ] {
            changed |= std::mem::replace(open, false);
        }
        changed
    }

    /// Dismiss every select / dropdown popup owned by this dialog. Called when the
    /// outer scroll container moves so a dropdown never stays anchored to a
    /// trigger that has scrolled away. Mirrors the basic select components.
    pub(crate) fn dismiss_dialog_select_popups(&mut self, cx: &mut Context<Self>) {
        let changed = self.close_dialog_select_popups();
        let workbench_changed = self.workbench.update(cx, |wb, wcx| {
            let changed = wb.font_select_open || wb.ui_font_select_open || wb.log_level_open;
            if changed {
                wb.font_select_open = false;
                wb.ui_font_select_open = false;
                wb.log_level_open = false;
                wcx.notify();
            }
            changed
        });
        if changed || workbench_changed {
            cx.notify();
        }
    }

    pub(in crate::shell) fn render_dialog_scrollbar(
        &self,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let handle = self.scroll_handle.clone();
        let paint_handle = handle.clone();
        let click_handle = handle.clone();
        let wheel_handle = handle.clone();
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let paint_bounds = bounds.clone();
        let thumb_color = to_hsla(if self.settings_scroll_drag.is_some() {
            ui.sb_thumb_active
        } else {
            ui.sb_thumb
        });
        div()
            .absolute()
            .top_0()
            .right(px(2.0))
            .bottom_0()
            .w(px(10.0))
            .child(
                canvas(
                    move |b, _, _| {
                        paint_bounds.set(Some(b));
                        (
                            paint_handle.offset().y / px(1.0),
                            paint_handle.max_offset().y / px(1.0),
                        )
                    },
                    move |bounds: Bounds<Pixels>,
                          (offset, maximum): (f32, f32),
                          window: &mut Window,
                          _| {
                        if maximum <= 1.0 {
                            return;
                        }
                        let geometry = create_scrollbar_geometry(
                            bounds.size.height / px(1.0),
                            maximum,
                            offset,
                        );
                        let thumb = geometry.thumb_size;
                        let y = geometry.thumb_start;
                        window.paint_quad(fill(
                            Bounds::new(
                                point(bounds.origin.x + px(2.0), bounds.origin.y + px(y)),
                                size(px(6.0), px(thumb)),
                            ),
                            thumb_color,
                        ));
                    },
                )
                .size_full(),
            )
            .child(
                div()
                    .id("settings-scrollbar")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                        Workbench::apply_vertical_wheel_to_handle(&wheel_handle, ev);
                        this.dismiss_dialog_select_popups(cx);
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            let maximum = click_handle.max_offset().y / px(1.0);
                            let Some(b) = bounds.get() else {
                                return;
                            };
                            if maximum <= 1.0 {
                                return;
                            }
                            let offset = click_handle.offset().y / px(1.0);
                            let geometry =
                                create_scrollbar_geometry(b.size.height / px(1.0), maximum, offset);
                            let thumb = geometry.thumb_size;
                            let travel = geometry.travel.max(1.0);
                            let top = geometry.thumb_start;
                            let relative_y = (ev.position.y - b.origin.y) / px(1.0);
                            let start = if relative_y >= top && relative_y <= top + thumb {
                                offset
                            } else {
                                let next = -((relative_y - thumb * 0.5 - geometry.inset) / travel)
                                    .clamp(0.0, 1.0)
                                    * maximum;
                                click_handle.set_offset(point(click_handle.offset().x, px(next)));
                                next
                            };
                            this.settings_scroll_drag =
                                Some((ev.position.y / px(1.0), start, travel));
                            this.dismiss_dialog_select_popups(cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
    }
}
