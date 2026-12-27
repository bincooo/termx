//! GPUI rendering for the Sender panel entity.
use crate::{ActiveField, NumberField, Panel, SendGranularity, SenderTargetMode};
use gpui::prelude::FluentBuilder;
use gpui::{AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render, ScrollEvent, SharedString, StatefulInteractiveElement, Styled, canvas, div, px};
use std::cell::Cell;
use std::rc::Rc;
use term_i18n::i18n;
use term_theme::{MetroMetrics, UiTokens};
use term_ui::{CaretFocus, IconName, TextViewport, Checkbox, create_icon, ImeAnchor, Radio, ScrollingTextHitbox, select_indicator, SelectMenu, select_option, select_trigger_shell, select_value, render_form_text, to_hsla, with_tooltip, Button};

impl Panel {
    #[allow(clippy::too_many_arguments)]
    fn render_number_input(
        &self,
        field: NumberField,
        width: f32,
        height: f32,
        unit_suffix: Option<&'static str>,
        at_min: bool,
        at_max: bool,
        panel_focus: CaretFocus,
        ui: &UiTokens,
        _m: &MetroMetrics,
        cx: &mut Context<Self>,
    ) -> impl gpui::IntoElement {
        let field_focused = self.active_field == ActiveField::Number(field) && panel_focus.focused;
        let dark = self.host.theme(&*cx).mode == term_theme::MetroThemeMode::Dark;
        let id_base = field.id();
        let focus = self.focus_handle.clone();
        let entity = cx.entity();
        let viewport = self
            .text_viewports
            .borrow_mut()
            .entry(id_base)
            .or_default()
            .clone();
        let draft = self.number_snapshot(field);
        let selection = draft.selection();
        let value_selected = (!selection.is_empty()).then_some((selection.start, selection.end));
        let caret_visible =
            self.caret_paintable(ActiveField::Number(field), panel_focus, value_selected);
        let down_entity = entity.clone();
        let drag_entity = entity.clone();
        let up_entity = entity.clone();
        let focus_down = focus.clone();
        let probe = match field {
            NumberField::Count => self.state.number_bounds[0].clone(),
            NumberField::Interval => self.state.number_bounds[1].clone(),
        };
        let overlay = canvas(
            move |bounds, _, _| {
                bounds_probe(probe.clone(), bounds);
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element();
        let press_entity = entity.clone();
        let step_entity = entity.clone();
        let wheel_entity = entity;
        draft
            .theme(ui, dark)
            .id_base(id_base)
            .value_id(format!("sender-number-{id_base}"))
            .viewport(viewport)
            .size(width, height)
            .focused(field_focused)
            .window_active(panel_focus.window_active)
            .caret_visible(caret_visible)
            .limits(at_min, at_max)
            .unit_suffix(unit_suffix)
            .step_tooltips(Some((
                i18n("Increase (hold Shift ×10)"),
                i18n("Decrease (hold Shift ×10)"),
            )))
            .overlay(Some(overlay))
            .on_down(move |pos, ev, window, app| {
                window.focus(&focus_down, app);
                down_entity.update(app, |panel, cx| {
                    let previous = panel.active_field == ActiveField::Number(field);
                    panel.start_number_edit(field, cx);
                    let draft = panel.number_field_mut(field);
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
                    panel.active_field = ActiveField::Number(field);
                    panel.editor_field.clear_marked();
                    panel.edit_dragging = ev.click_count < 2;
                    panel.reset_caret();
                    cx.notify();
                });
            })
            .on_drag(move |pos, app| {
                drag_entity.update(app, |panel, cx| {
                    if panel.edit_dragging
                        && panel.active_field == ActiveField::Number(field)
                        && let Some(draft) = panel.number_fields.get_mut(&field)
                    {
                        draft.set_cursor(pos.min(draft.text().len()));
                        panel.reset_caret();
                        cx.notify();
                    }
                });
            })
            .on_up(move |app| {
                up_entity.update(app, |panel, _| panel.edit_dragging = false);
            })
            .on_press(move |window, app| {
                press_entity.update(app, |panel, cx| {
                    window.focus(&panel.focus_handle, cx);
                    panel.start_number_edit(field, cx);
                    cx.notify();
                });
            })
            .on_step(move |up, shift, window, app| {
                let mult = if shift { 10 } else { 1 };
                step_entity.update(app, |panel, cx| {
                    window.focus(&panel.focus_handle, cx);
                    panel.commit_number_edit(cx);
                    panel.step_number(field, if up { mult } else { -mult }, cx);
                    panel.start_number_edit(field, cx);
                });
            })
            .on_wheel(move |raw, shift, window, app| {
                let mut handled = false;
                wheel_entity.update(app, |panel, cx| {
                    if panel.active_field != ActiveField::Number(field)
                        || !panel.focus_handle.is_focused(window)
                        || !window.is_window_active()
                        || raw.abs() < 0.05
                    {
                        return;
                    }
                    handled = true;
                    let mult = if shift { 10 } else { 1 };
                    panel.commit_number_edit(cx);
                    if raw > 0.0 && !at_max {
                        panel.step_number(field, mult, cx);
                    } else if raw < 0.0 && !at_min {
                        panel.step_number(field, -mult, cx);
                    }
                    panel.start_number_edit(field, cx);
                });
                handled
            })
    }

    pub(crate) fn step_number(&mut self, field: NumberField, delta: i32, cx: &mut Context<Self>) {
        match field {
            NumberField::Count => self.state.step_repeat(delta),
            NumberField::Interval => self.state.step_interval(delta),
        }
        cx.notify();
    }

    fn editor_line_content(
        &self,
        line: &str,
        start: usize,
        is_cursor_line: bool,
        panel_focus: CaretFocus,
        ui: &UiTokens,
    ) -> gpui::Div {
        let field_focused = self.active_field == ActiveField::Editor && panel_focus.focused;
        let (anchor, cursor) = self.editor_selection(&self.state.buffer);
        let lo = anchor.min(cursor);
        let hi = anchor.max(cursor);
        let end = start + line.len();
        let full_selection = (lo < hi).then_some((lo, hi));
        let raw_selection = (lo < hi && lo < end && hi > start).then_some((
            lo.saturating_sub(start).min(line.len()),
            hi.saturating_sub(start).min(line.len()),
        ));
        let at = cursor.saturating_sub(start).min(line.len());
        render_form_text(
            line.to_string(),
            at,
            term_ui::visible_selection(field_focused, panel_focus.window_active, raw_selection),
            self.caret_paintable(ActiveField::Editor, panel_focus, full_selection)
                && is_cursor_line,
            term_ui::FormTextColors::from_ui(ui),
        )
    }

    fn render_scrollbar(&self, ui: &UiTokens, cx: &mut Context<Self>) -> AnyElement {
        term_ui::PanelScrollbar::new(&self.scroll_handle, to_hsla(ui.sb_thumb), cx.entity().downgrade())
            .into_any_element()
    }

    /// Build the in-window target dropdown menu for the app's popover layer.
    #[allow(clippy::too_many_arguments)]
    pub fn render_target_menu(
        &self,
        ui: &UiTokens,
        left: f32,
        top: f32,
        width: f32,
        actual_h: f32,
        menu_h: f32,
        anim_seq: u64,
        slide_dir: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<AnyElement> = SenderTargetMode::ALL
            .into_iter()
            .enumerate()
            .map(|(i, mode)| {
                select_option(("pop-st-mode", i), ui, self.state.target_mode == mode)
                    .on_click(cx.listener(move |panel, _, _, cx| {
                        panel.state.target_mode = mode;
                        panel.host.close_popovers(&mut *cx);
                        cx.notify();
                    }))
                    .child(select_value(i18n(mode.label())))
                    .into_any_element()
            })
            .collect();
        SelectMenu::positioned("popover-sender-target", ui, left, top, width, actual_h)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .scroll_rows(
                "sender-select-list",
                rows,
                &self.state.select_scroll,
                menu_h > actual_h + 0.5,
            )
            .slide_animation(("pop-st-anim", anim_seq), slide_dir, top)
            .into_any_element()
    }

    /// Current target mode, for the app's native popup shell.
    #[must_use]
    pub fn target_mode(&self) -> SenderTargetMode {
        self.state.target_mode
    }

    /// Target dropdown options for the native popup shell.
    #[must_use]
    pub fn target_options(&self) -> Vec<(SenderTargetMode, bool, &'static str)> {
        SenderTargetMode::ALL
            .into_iter()
            .map(|mode| (mode, self.state.target_mode == mode, mode.label()))
            .collect()
    }
}

fn bounds_probe(
    probe: Rc<Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
    bounds: gpui::Bounds<gpui::Pixels>,
) -> gpui::Bounds<gpui::Pixels> {
    probe.set(Some(bounds));
    bounds
}

impl Render for Panel {
    fn render(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.host.theme(&*cx);
        let ui = &theme.ui;
        let m = &theme.metrics;
        let mono_family = self.host.mono_font_family(&*cx);
        let panel_focus = CaretFocus::new(&self.focus_handle, window);
        let is_editor_focused = self.active_field == ActiveField::Editor && panel_focus.focused;
        let raw_lines: Vec<String> = self
            .state
            .buffer
            .split('\n')
            .map(ToOwned::to_owned)
            .collect();
        let clamped_cur = self.state.cursor.min(self.state.buffer.len());
        let cursor_line_idx = self.state.buffer[..clamped_cur]
            .bytes()
            .filter(|&b| b == b'\n')
            .count();
        let is_line = self.state.granularity == SendGranularity::Line;
        let (_, interval_unit) = self.state.interval_value_and_unit();
        let rep_at_min = self.state.is_repeat_at_min();
        let rep_at_max = self.state.is_repeat_at_max();
        let int_at_min = self.state.is_interval_at_min();
        let int_at_max = self.state.is_interval_at_max();
        let show_target_picker = self.state.target_mode == SenderTargetMode::Select;
        let target_open = self.host.target_popover_open(&*cx);
        let tabs = if show_target_picker {
            self.host.tabs(&*cx)
        } else {
            Vec::new()
        };

        div()
            .id("sender-panel")
            .track_focus(&self.focus_handle)
            .capture_any_mouse_down(cx.listener(|panel, _, window, cx| {
                window.focus(&panel.focus_handle, cx);
            }))
            .on_key_down(cx.listener(|panel, ev, window, cx| {
                term_ui::event::TextFieldHost::on_text_key_down(panel, ev, window, cx);
            }))
            .flex_1()
            .w_full()
            .bg(to_hsla(ui.sender_bg))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_h(px(34.0))
                    .w_full()
                    .px(px(8.0))
                    .py(px(4.0))
                    .bg(to_hsla(ui.sender_bg))
                    .border_b_1()
                    .border_color(to_hsla(ui.line_soft))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .line_height(px(24.0))
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                Button::new("sender-play", gpui::transparent_black(), to_hsla(ui.sender_play), to_hsla(ui.hover), to_hsla(ui.hover)).w(px(26.0)).h(px(24.0)).px(px(0.0)).active_bg(to_hsla(ui.active)).tab_stop(false).tooltip(i18n("Send now (Ctrl+Enter)"), ui).leading_icon(IconName::Play, 15.0, to_hsla(ui.sender_play))
                                .on_click(cx.listener(
                                    |panel, _, _, cx| {
                                        panel.dispatch(cx);
                                    },
                                )),
                            )
                            .child(if self.state.is_running {
                                Button::new("sender-stop", gpui::transparent_black(), to_hsla(ui.sender_stop), to_hsla(ui.hover), to_hsla(ui.hover)).w(px(26.0)).h(px(24.0)).px(px(0.0)).active_bg(to_hsla(ui.active)).tab_stop(false).tooltip(i18n("Stop sending"), ui).leading_icon(IconName::Stop, 14.0, to_hsla(ui.sender_stop))
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    panel.stop_run(cx);
                                }))
                                .into_any_element()
                            } else {
                                with_tooltip(
                                    div()
                                        .id("sender-stop-idle")
                                        .w(px(26.0))
                                        .h(px(24.0))
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_default()
                                        .hover(|s| s.bg(gpui::transparent_black()))
                                        .child(create_icon(
                                            IconName::Stop,
                                            14.0,
                                            to_hsla(ui.faint),
                                        )),
                                    i18n("Stop sending"),
                                    ui,
                                )
                                .into_any_element()
                            }),
                    )
                    .child(div().w(px(1.0)).h(px(16.0)).bg(to_hsla(ui.line)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(m.ui_font_size))
                                    .text_color(to_hsla(ui.muted))
                                    .h(px(24.0))
                                    .line_height(px(24.0))
                                    .child(i18n("By:")),
                            )
                            .child(
                                Radio::new("sender-gran-line", is_line, i18n("Line"), ui)
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.commit_number_edit(cx);
                                        let old = panel.state.granularity;
                                        if old != SendGranularity::Line {
                                            panel.record_value_change(crate::SenderValueField::Granularity, crate::SenderUndo::Granularity(old));
                                        }
                                        panel.state.granularity = SendGranularity::Line;
                                        cx.notify();
                                    }))
                                    .tooltip(i18n("Send by line (append Enter)"), ui),
                            )
                            .child(
                                Radio::new("sender-gran-char", !is_line, i18n("Char"), ui)
                                    .on_click(cx.listener(|panel, _, _, cx| {
                                        panel.commit_number_edit(cx);
                                        let old = panel.state.granularity;
                                        if old != SendGranularity::Char {
                                            panel.record_value_change(crate::SenderValueField::Granularity, crate::SenderUndo::Granularity(old));
                                        }
                                        panel.state.granularity = SendGranularity::Char;
                                        cx.notify();
                                    }))
                                    .tooltip(i18n("Send character by character"), ui),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(m.ui_font_size))
                                    .text_color(to_hsla(ui.muted))
                                    .h(px(24.0))
                                    .line_height(px(24.0))
                                    .child(i18n("Count:")),
                            )
                            .child(self.render_number_input(
                                NumberField::Count,
                                66.0,
                                24.0,
                                None,
                                rep_at_min,
                                rep_at_max,
                                panel_focus,
                                ui,
                                m,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(m.ui_font_size))
                                    .text_color(to_hsla(ui.muted))
                                    .h(px(24.0))
                                    .line_height(px(24.0))
                                    .child(i18n("Interval:")),
                            )
                            .child(self.render_number_input(
                                NumberField::Interval,
                                86.0,
                                24.0,
                                Some(interval_unit),
                                int_at_min,
                                int_at_max,
                                panel_focus,
                                ui,
                                m,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(px(m.ui_font_size))
                                    .text_color(to_hsla(ui.muted))
                                    .h(px(24.0))
                                    .line_height(px(24.0))
                                    .child(i18n("Target:")),
                            )
                            .child({
                                let bounds_probe = self.state.target_bounds.clone();
                                div()
                                    .relative()
                                    .w(px(148.0))
                                    .h(px(24.0))
                                    .child(
                                        canvas(
                                            move |bounds, _window, _cx| {
                                                bounds_probe.set(Some(bounds));
                                            },
                                            |_bounds, (), _window, _cx| {},
                                        )
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .size_full(),
                                    )
                                    .child(
                                        select_trigger_shell(
                                            "sender-target-select",
                                            ui,
                                            target_open,
                                        )
                                        .size_full()
                                        .on_click(cx.listener(|panel, _, window, cx| {
                                            panel.host.toggle_target_popover(window, &mut *cx);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .h_full()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .line_height(px(22.0))
                                                .text_size(px(m.ui_font_size))
                                                .text_color(to_hsla(ui.ink))
                                                .child(i18n(self.state.target_mode.label())),
                                        )
                                        .child(
                                            select_indicator(
                                                if target_open {
                                                    IconName::ChevronUp
                                                } else {
                                                    IconName::ChevronDown
                                                },
                                                13.0,
                                                to_hsla(if target_open {
                                                    ui.ink
                                                } else {
                                                    ui.muted
                                                }),
                                            ),
                                        ),
                                    )
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("sender-editor-box")
                                    .on_drop(cx.listener(
                                        |panel, paths: &gpui::ExternalPaths, window, cx| {
                                            cx.stop_propagation();
                                            panel.insert_paths(paths, window, cx);
                                        },
                                    ))
                                    .relative()
                                    .when(is_editor_focused, |el| {
                                        el.child(ImeAnchor::new(
                                            cx.entity(),
                                            self.focus_handle.clone(),
                                        ))
                                    })
                                    .size_full()
                                    .overflow_y_scroll()
                                    .restrict_scroll_to_axis()
                                    .track_scroll(&self.scroll_handle)
                                    .on_scroll(cx.listener(|_, _: &ScrollEvent, _, cx| {
                                        cx.notify();
                                    }))
                                    .bg(to_hsla(ui.sender_bg))
                                    .cursor_text()
                                    .on_click(cx.listener(|panel, _, window, cx| {
                                        window.focus(&panel.focus_handle, cx);
                                        panel.commit_number_edit(cx);
                                        panel.active_field = ActiveField::Editor;
                                        panel.state.cursor = panel.state.buffer.len();
                                        panel.editor_field.set_anchor(panel.state.cursor);
                                        panel.editor_field.clear_marked();
                                        panel.reset_caret();
                                        cx.notify();
                                    }))
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(5.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .flex_row()
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h_full()
                                                    .bg(to_hsla(ui.sender_bg))
                                                    .border_r_1()
                                                    .border_color(to_hsla(ui.line_soft)),
                                            )
                                            .child(div().flex_1().h_full()),
                                    )
                                    .children(raw_lines.into_iter().enumerate().map(
                                        |(idx, line)| {
                                            let is_cur_line =
                                                is_editor_focused && idx == cursor_line_idx;
                                            let line_start = self
                                                .state
                                                .buffer
                                                .split('\n')
                                                .take(idx)
                                                .map(|s| s.len() + 1)
                                                .sum::<usize>();
                                            let mono_g = mono_family.clone();
                                            let mono_t = mono_family.clone();
                                            let content = self.editor_line_content(
                                                &line,
                                                line_start,
                                                is_cur_line,
                                                panel_focus,
                                                ui,
                                            );
                                            let entity: Entity<Panel> = cx.entity();
                                            let down_entity = entity.clone();
                                            let drag_entity = entity.clone();
                                            let up_entity = entity.clone();
                                            let focus_down = self.focus_handle.clone();
                                            let hitbox = ScrollingTextHitbox::new(
                                                SharedString::from(format!(
                                                    "sender-line-{line_start}"
                                                )),
                                                line.clone(),
                                                content,
                                                false,
                                                TextViewport::default(),
                                                None)
                                                .on_down(move |pos, ev, window, app| {
                                                    window.focus(&focus_down, app);
                                                    down_entity.update(app, |panel, cx| {
                                                        panel.commit_number_edit(cx);
                                                        panel.active_field = ActiveField::Editor;
                                                        let cursor = line_start + pos;
                                                        if !ev.modifiers.shift {
                                                            panel.editor_field.set_anchor(cursor);
                                                        }
                                                        panel.state.cursor = cursor;
                                                        if ev.click_count >= 2 {
                                                            panel.editor_field.set_anchor(0);
                                                            panel.state.cursor =
                                                                panel.state.buffer.len();
                                                        }
                                                        panel.editor_field.clear_marked();
                                                        panel.edit_dragging = ev.click_count < 2;
                                                        panel.reset_caret();
                                                        cx.notify();
                                                    });
                                                })
                                                .on_drag(move |pos, app| {
                                                    drag_entity.update(app, |panel, cx| {
                                                        if panel.edit_dragging
                                                            && panel.active_field
                                                                == ActiveField::Editor
                                                        {
                                                            panel.state.cursor = line_start + pos;
                                                            panel.reset_caret();
                                                            cx.notify();
                                                        }
                                                    });
                                                })
                                                .on_up(move |app| {
                                                    up_entity.update(app, |panel, _| {
                                                        panel.edit_dragging = false;
                                                    });
                                                }
                                            );
                                            div()
                                                .w_full()
                                                .h(px(20.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .w(px(36.0))
                                                        .h_full()
                                                        .px(px(7.0))
                                                        .bg(to_hsla(ui.sender_bg))
                                                        .border_r_1()
                                                        .border_color(to_hsla(ui.line_soft))
                                                        .flex()
                                                        .items_center()
                                                        .justify_end()
                                                        .font_family(mono_g)
                                                        .text_size(px(m.ui_font_size))
                                                        .line_height(px(20.0))
                                                        .text_color(if is_cur_line {
                                                            to_hsla(ui.ink)
                                                        } else {
                                                            to_hsla(ui.gutter_ink)
                                                        })
                                                        .child((idx + 1).to_string()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .h_full()
                                                        .px(px(8.0))
                                                        .flex()
                                                        .items_center()
                                                        .font_family(mono_t)
                                                        .text_size(px(m.ui_font_size))
                                                        .line_height(px(20.0))
                                                        .text_color(to_hsla(ui.ink))
                                                        .child(hitbox),
                                                )
                                        },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .w_full()
                                            .min_h(px(5.0))
                                            .flex()
                                            .flex_row()
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h_full()
                                                    .bg(to_hsla(ui.sender_bg))
                                                    .border_r_1()
                                                    .border_color(to_hsla(ui.line_soft)),
                                            )
                                            .child(div().flex_1().h_full()),
                                    ),
                            )
                            .child(self.render_scrollbar(ui, cx)),
                    )
                    .when(show_target_picker, |el| {
                        el.child(
                            div()
                                .w(px(210.0))
                                .h_full()
                                .border_l_1()
                                .border_color(to_hsla(ui.line_soft))
                                .bg(to_hsla(ui.panel))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .h(px(24.0))
                                        .px(px(10.0))
                                        .border_b_1()
                                        .border_color(to_hsla(ui.line_soft))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .text_size(px(m.ui_font_size))
                                        .text_color(to_hsla(ui.muted))
                                        .child(i18n("Select session"))
                                        .child(format!(
                                            "{}/{}",
                                            self.state.selected_tab_ids.len(),
                                            tabs.len()
                                        )),
                                )
                                .children(tabs.into_iter().enumerate().map(|(i, tab)| {
                                    let tid = tab.id.clone();
                                    let checked = self.state.selected_tab_ids.contains(&tid);
                                    Checkbox::new(("sender-pick-tab", i), checked, "", ui)
                                        .px(px(10.0))
                                        .h(px(24.0))
                                        .child(
                                            div()
                                                .text_size(px(m.ui_font_size))
                                                .text_color(to_hsla(ui.ink))
                                                .child(tab.title),
                                        )
                                        .on_click(cx.listener(move |panel, _, _, cx| {
                                            let was_present = panel.state.selected_tab_ids.contains(&tid);
                                            panel.record_value_change(
                                                crate::SenderValueField::PickTab(tid.clone()),
                                                crate::SenderUndo::Membership { tab: tid.clone(), was_present },
                                            );
                                            if let Some(pos) = panel
                                                .state
                                                .selected_tab_ids
                                                .iter()
                                                .position(|x| x == &tid)
                                            {
                                                panel.state.selected_tab_ids.remove(pos);
                                            } else {
                                                panel.state.selected_tab_ids.push(tid.clone());
                                            }
                                            cx.notify();
                                        }))
                                })),
                        )
                    }),
            )
    }
}
