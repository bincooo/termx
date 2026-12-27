//! Terminal find bar: find-state transitions, find-caret blink plumbing
//! and the find-bar rendering. The find fields themselves live on
//! `TerminalView` in the crate root; this module only groups the
//! find-related methods.
use super::*;
use crate::ime;

impl TerminalView {
    /// An activity event on the find bar (focus, typing, navigation, paste,
    /// IME edit, click positioning, drag-select, programmatic rewrite): show
    /// the find caret and restart its blink phase. Does not touch the terminal
    /// cursor, whose blink is driven by its own 528ms pump.
    pub(super) fn reset_find_caret(&mut self) {
        self.find_caret_blink.reset();
    }

    /// Clear find-input sub-focus; returns whether it was set.
    pub(super) fn clear_find_focus(&mut self) -> bool {
        let had_focus = self.find_focused || self.find_caret_active;
        self.find_focused = false;
        self.find_caret_active = false;
        had_focus
    }

    /// Close the find bar and drop its search highlight.
    pub(super) fn close_find_bar(&mut self) {
        self.find_open = false;
        self.clear_find_focus();
        self.session.set_search(String::new());
    }

    /// Move keyboard sub-focus from the find input back to the terminal grid:
    /// the caret and selection highlight hide and typing reaches the shell.
    pub(super) fn leave_find_input(&mut self, cx: &mut Context<Self>) {
        if self.find_open && self.clear_find_focus() {
            cx.notify();
        }
    }

    /// One global-tick step for the find-bar caret; flips the phase only while
    /// the find bar is open and truly focused in an active window, so an
    /// unfocused or inactive surface never toggles or notifies. Called from
    /// the single 530ms tick in the application shell, never from a private
    /// timer.
    pub fn tick_caret(&mut self, cx: &mut Context<Self>) {
        self.find_caret_blink
            .tick_notify(self.find_open && self.find_caret_active, cx);
    }

    /// Whether the find-bar caret should be painted: the find bar is open and
    /// focused, the window is OS-active, the selection is collapsed and the
    /// blink phase is visible. Render-time focus facts are the source of
    /// truth, and the terminal cursor's blink state is irrelevant here.
    #[doc(hidden)]
    #[must_use]
    pub fn find_caret_paintable(&self, focus: term_ui::CaretFocus) -> bool {
        let (anchor, cursor) = self.find_selection();
        let selection = term_ui::selection_range(anchor, cursor);
        self.find_caret_blink
            .paintable(focus, self.find_open && self.find_focused, selection)
    }

    /// The find field's selection as `(anchor, cursor)` byte offsets, clamped
    /// to the query. The data is always kept, blurred or not.
    #[doc(hidden)]
    #[must_use]
    pub fn find_selection(&self) -> (usize, usize) {
        self.find_field.selection_for(&self.find_query)
    }

    pub fn toggle_find(&mut self, cx: &mut Context<Self>) {
        self.ime_preedit.clear();
        if !self.find_open
            && self.all_selection.is_none()
            && let Some(selection) = self.selected_text()
            && !selection.contains(['\r', '\n'])
            && selection.chars().count() <= 200
        {
            self.find_query = selection;
            self.find_field.clear_history();
        }
        self.find_open = !self.find_open;
        self.find_focused = self.find_open;
        self.find_caret_active = self.find_open;
        let len = self.find_query.len();
        self.find_field.set_selection(len, len);
        // Opening/closing the find bar is an activity event: a freshly focused
        // find bar shows its caret immediately.
        self.reset_find_caret();
        self.session.set_search(if self.find_open {
            self.find_query.clone()
        } else {
            String::new()
        });
        cx.notify();
    }

    pub(super) fn insert_find_text(
        &mut self,
        lo: usize,
        hi: usize,
        text: &str,
        run: Option<term_ui::EditRun>,
    ) {
        let room = 1024usize.saturating_sub(self.find_query.len() - (hi - lo));
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end > 0 || lo != hi {
            let current = self.find_query.clone();
            self.find_field.record_edit(&current, run);
        }
        self.find_query.replace_range(lo..hi, &text[..end]);
        let caret = lo + end;
        self.find_field.set_selection(caret, caret);
        self.reset_find_caret();
    }

}

impl TerminalView {
    pub(super) fn render_find_bar(
        &self,
        focus: term_ui::CaretFocus,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ui = &self.theme.ui;
        let hit_label = if self.find_query.is_empty() {
            String::new()
        } else if self.snapshot.search.query.as_ref() != self.find_query
            || self.snapshot.search.pending
        {
            i18n("Searching...").to_owned()
        } else if self.snapshot.search.failed {
            i18n("Search failed").to_owned()
        } else if self.snapshot.search.total == 0 {
            i18n("No matches").to_owned()
        } else {
            format!(
                "{}/{}",
                self.snapshot.search.selected.map_or(0, |i| i + 1),
                self.snapshot.search.total
            )
        };
        let query_display = if self.find_query.is_empty() && self.ime_preedit.is_empty() {
            i18n("Find").to_owned()
        } else {
            format!("{}{}", self.find_query, self.ime_preedit)
        };
        let (anchor, cursor) = self.find_selection();
        let preedit_len = self.ime_preedit.len();
        let displayed = format!(
            "{}{}{}",
            &self.find_query[..cursor],
            self.ime_preedit,
            &self.find_query[cursor..]
        );
        let caret_visible = self.find_caret_paintable(focus);
        let find_selection = focus.visible_selection(
            self.find_open && self.find_focused,
            term_ui::selection_range(anchor, cursor),
        );
        let display = if displayed.is_empty() {
            query_display
        } else {
            displayed.clone()
        };
        let entity = cx.entity();
        let drag_entity = entity.clone();
        let up_entity = entity.clone();
        let input_focus = self.focus_handle.clone();
        let to_query_index = move |pos: usize| {
            if pos <= cursor {
                pos
            } else {
                pos.saturating_sub(preedit_len).max(cursor)
            }
        };
        let input = term_ui::TextField::owned(displayed, anchor, cursor + preedit_len, None)
            .id("terminal-find-text")
            .display(display)
            .focused(true)
            .paint_selection(find_selection)
            .caret_visible(caret_visible)
            .colors(term_ui::EditableTextColors::from_ui(ui))
            .viewport(self.find_viewport.clone())
            .hitbox_cursor(Some(cursor + preedit_len))
            .on_down(move |pos, ev, window, cx| {
                window.focus(&input_focus, cx);
                entity.update(cx, |this, cx| {
                    let pos = to_query_index(pos).min(this.find_query.len());
                    if ev.click_count >= 2 {
                        let len = this.find_query.len();
                        this.find_field.set_selection(0, len);
                    } else {
                        if !ev.modifiers.shift {
                            this.find_field.set_anchor(pos);
                        }
                        this.find_field.set_cursor(pos);
                    }
                    this.find_dragging = ev.click_count < 2;
                    this.ime_preedit.clear();
                    // Clicking the find input focuses the find field and is an
                    // activity event: show the caret immediately.
                    this.find_focused = true;
                    this.find_caret_active = true;
                    this.reset_find_caret();
                    cx.notify();
                });
            })
            .on_drag(move |pos, cx| {
                drag_entity.update(cx, |this, cx| {
                    if this.find_dragging {
                        let pos = to_query_index(pos).min(this.find_query.len());
                        this.find_field.set_cursor(pos);
                        this.reset_find_caret();
                        cx.notify();
                    }
                });
            })
            .on_up(move |cx| {
                up_entity.update(cx, |this, _| this.find_dragging = false);
            }
        );
        div()
            .occlude()
            .absolute()
            .top_0()
            .right(px(14.0))
            .h(px(40.0))
            .bg(to_hsla(ui.panel))
            .border_1()
            .border_color(to_hsla(ui.line))
            .px(px(7.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(2.0))
            .child(
                div().flex().items_center().gap(px(0.0)).child(
                    div()
                        .id("terminal-find-input")
                        .relative()
                        .cursor_text()
                        .child(ime::anchor(cx.entity(), self.focus_handle.clone()))
                        .w(px(250.0))
                        .h(px(26.0))
                        .px(px(6.0))
                        .bg(to_hsla(ui.control_bg))
                        .border_1()
                        .border_color(to_hsla(
                            if self.theme.mode == term_theme::MetroThemeMode::Dark && !focus.focused
                            {
                                ui.control_line
                            } else {
                                ui.control_focus
                            },
                        ))
                        .hover(|s| {
                            s.border_color(to_hsla(ui.control_focus))
                                .bg(to_hsla(ui.control_hover))
                        })
                        .flex()
                        .items_center()
                        .text_size(px(12.0))
                        .text_color(if self.find_query.is_empty() {
                            to_hsla(ui.muted)
                        } else {
                            to_hsla(ui.ink)
                        })
                        .child(input)
                        .when(
                            caret_visible
                                && self.find_query.is_empty()
                                && self.ime_preedit.is_empty(),
                            |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .left(px(6.0))
                                        .top(px(5.0))
                                        .w(px(FORM_CARET_WIDTH))
                                        .h(px(FORM_CARET_HEIGHT))
                                        .bg(to_hsla(ui.caret)),
                                )
                            },
                        )
                        .when(!hit_label.is_empty(), |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .right(px(5.0))
                                    .px(px(2.0))
                                    .bg(to_hsla(ui.control_bg))
                                    .text_size(px(11.0))
                                    .text_color(to_hsla(ui.muted))
                                    .child(hit_label),
                            )
                        }),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(Button::new("find-prev", gpui::transparent_black(), gpui::transparent_black(), to_hsla(ui.hover), to_hsla(ui.hover)).tab_stop(false).px(px(0.0)).active_bg(to_hsla(ui.active)).tooltip(i18n("Previous match (Shift+Enter)"), ui,)
                            .w(px(24.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.snapshot.search.query.as_ref() == this.find_query
                                    && !this.snapshot.search.pending
                                {
                                    this.session.navigate_search(true);
                                    cx.notify();
                                }
                            }))
                            .leading_icon(IconName::ArrowUp, 14.0, to_hsla(ui.muted)))
                    .child(Button::new("find-next", gpui::transparent_black(), gpui::transparent_black(), to_hsla(ui.hover), to_hsla(ui.hover)).tab_stop(false).px(px(0.0)).active_bg(to_hsla(ui.active)).tooltip(i18n("Next match (Enter)"), ui,)
                            .w(px(24.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.snapshot.search.query.as_ref() == this.find_query
                                    && !this.snapshot.search.pending
                                {
                                    this.session.navigate_search(false);
                                    cx.notify();
                                }
                            }))
                            .leading_icon(IconName::ArrowDown, 14.0, to_hsla(ui.muted)))
                    .child(Button::new("find-all", if self.find_all {
                                to_hsla(ui.active)
                            } else {
                                gpui::transparent_black()
                            }, if self.find_all {
                                to_hsla(ui.active)
                            } else {
                                gpui::transparent_black()
                            }, to_hsla(ui.active), to_hsla(ui.active)).tab_stop(false).tooltip(i18n("Toggle highlighting all matches"), ui,)
                            .w(px(24.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.find_all = !this.find_all;
                                cx.notify();
                            }))
                            .leading_icon(IconName::List, 14.0, to_hsla(ui.muted)))
                    .child(Button::new("find-close", gpui::transparent_black(), gpui::transparent_black(), to_hsla(ui.hover), to_hsla(ui.hover)).tab_stop(false).px(px(0.0)).active_bg(to_hsla(ui.active)).tooltip(i18n("Close find bar (Esc)"), ui,)
                            .w(px(24.0))
                            .h(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_find_bar();
                                cx.notify();
                            }))
                            .leading_icon(IconName::Close, 14.0, to_hsla(ui.muted))),
            )
    }
}
