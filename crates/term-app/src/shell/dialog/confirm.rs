use super::*;

pub(in crate::shell) struct NativeCloseConfirmation {
    workbench: WeakEntity<Workbench>,
    parent: WindowHandle<Workbench>,
    dialog: WindowDialog,
    generation: u64,
    pub(in crate::shell) focus: FocusHandle,
}

impl NativeCloseConfirmation {
    fn finish(&self, confirm: bool, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.parent;
        let expected = self.dialog;
        let generation = self.generation;
        window.remove_window();
        cx.defer(move |app| {
            let _ = parent.update(app, |wb, main, cx| {
                if wb.dialog_state.window_dialog == Some(expected)
                    && wb.dialog_state.confirmation_generation == generation
                {
                    if confirm {
                        wb.submit_window_dialog(main, cx);
                    } else {
                        wb.cancel_window_dialog(main, cx);
                    }
                }
            });
        });
    }
}

impl Render for NativeCloseConfirmation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(wb) = self.workbench.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let state = wb.read(cx);
        if state.dialog_state.window_dialog != Some(self.dialog)
            || state.dialog_state.confirmation_generation != self.generation
            || !state.dialog_state.native_confirmation_open
        {
            window.remove_window();
            return div().into_any_element();
        }
        let ui = state.theme.ui;
        let (title, message, action) = match self.dialog {
            WindowDialog::CloseTabs => (
                i18n("Close terminal tabs"),
                i18n_args(
                    "Close {count} terminal tab(s)? Their sessions will end.",
                    &[("count", &state.pending_close_tabs.len().to_string())],
                ),
                i18n("Close tabs"),
            ),
            WindowDialog::Exit => {
                let n = state.total_session_count();
                (
                    i18n("Exit MetroTerm?"),
                    i18n_args(
                        "Exit MetroTerm? {count} terminal session(s) across all workspaces will end.",
                        &[("count", &n.to_string())],
                    ),
                    i18n("Exit"),
                )
            }
            WindowDialog::Close(index) => {
                let name = state
                    .windows
                    .get(index)
                    .map(|w| w.name.as_str())
                    .unwrap_or("");
                let count = state.window_session_count(index);
                let msg = i18n_args(
                    "Close {name}? {count} terminal sessions will end.",
                    &[("name", name), ("count", &count.to_string())],
                );
                (i18n("Close window"), msg, i18n("Close window"))
            }
            _ => {
                window.remove_window();
                return div().into_any_element();
            }
        };
        Dialog::native(&ui, i18n("Window"), title)
            .id("native-close-confirmation")
            .track_focus(&self.focus)
            .font_family(Workbench::ui_font_family(window))
            .text_color(to_hsla(ui.ink))
            .bg(to_hsla(ui.menu_bg))
            .border_1()
            .border_color(to_hsla(ui.window_border))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                match () {
                    _ if term_ui::event::is_escape_key(&ev.keystroke) => this.finish(false, window, cx),
                    _ if term_ui::event::is_enter_key(&ev.keystroke) => this.finish(true, window, cx),
                    _ => {}
                }
            }))
            .padded()
            .child(div().text_size(term_ui::ui_text_size(12.0)).child(message))
            .footer(
                DialogFooter::new(&ui)
                    .child(
                        Button::secondary("native-confirm-cancel", &ui)
                            .child(i18n("Cancel"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.finish(false, window, cx)),
                            ),
                    )
                    .child(
                        Button::primary("native-confirm-submit", &ui)
                            .child(action)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.finish(true, window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Workbench {
    pub(in crate::shell) fn open_native_confirmation(
        &mut self,
        dialog: WindowDialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = window.window_handle().downcast::<Workbench>() else {
            return;
        };
        let bounds = window.bounds();
        let wb = cx.entity();
        let generation = self.dialog_state.confirmation_generation;
        cx.defer(move |app| {
            if wb.read(app).dialog_state.window_dialog != Some(dialog)
                || wb.read(app).dialog_state.confirmation_generation != generation
            {
                return;
            }
            let size = size(px(390.0), px(160.0));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    bounds.center() - point(size.width * 0.5, size.height * 0.5),
                    size,
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some(SharedString::from(i18n("Confirm"))),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                // Dialog windows always hide the native titlebar and draw
                // their own chrome; the native-titlebar preference applies
                // to the main window only.
                window_decorations: Some(WindowDecorations::Client),
                kind: WindowKind::Dialog,
                focus: true,
                show: true,
                is_movable: true,
                is_resizable: false,
                is_minimizable: false,
                app_id: Some("metroterm".to_owned()),
                ..Default::default()
            };
            // The root may render during open_window, so publish the modal state first.
            wb.update(app, |wb, cx| {
                wb.dialog_state.native_confirmation_open = true;
                cx.notify();
            });
            let weak = wb.downgrade();
            let result = app.open_window(options, move |window, cx| {
                window.on_window_should_close(cx, move |_, app| {
                    let _ = parent.update(app, |wb, main, cx| {
                        if wb.dialog_state.window_dialog == Some(dialog)
                            && wb.dialog_state.confirmation_generation == generation
                        {
                            wb.cancel_window_dialog(main, cx);
                        }
                    });
                    true
                });
                let entity = cx.new(|cx| NativeCloseConfirmation {
                    workbench: weak,
                    parent,
                    dialog,
                    generation,
                    focus: cx.focus_handle(),
                });
                entity.update(cx, |this, cx| {
                    if let Some(wb) = this.workbench.upgrade() {
                        cx.observe(&wb, |_, _, cx| cx.notify()).detach();
                    }
                    window.focus(&this.focus, cx);
                });
                entity
            });
            match result {
                Ok(handle) => wb.update(app, |wb, cx| {
                    if wb.dialog_state.confirmation_generation == generation {
                        wb.dialog_state.confirmation_window = Some(handle);
                        cx.notify();
                    }
                }),
                Err(_) => wb.update(app, |wb, cx| {
                    if wb.dialog_state.window_dialog == Some(dialog)
                        && wb.dialog_state.confirmation_generation == generation
                    {
                        wb.dialog_state.native_confirmation_open = false;
                        cx.notify();
                    }
                }),
            }
        });
    }
}
