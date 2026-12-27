//! 新建/编辑会话对话框：渲染（`MetroDialogWindow`）与提交逻辑（`Workbench`，见 `draft.rs`）。

mod draft;

use super::*;

fn jump_hop_label(hop: &term_core::SshJump) -> String {
    let host = if hop.host.contains(':') {
        format!("[{}]", hop.host)
    } else {
        hop.host.clone()
    };
    format!(
        "{}@{}:{} · {}",
        hop.username,
        host,
        hop.port,
        i18n(hop.auth.label())
    )
}

fn ssh_auth_hint(auth: SshAuthPreference) -> &'static str {
    match auth {
        SshAuthPreference::Auto => {
            "Tries agent keys, then a key file, then a password. Methods can be changed after a failed attempt."
        }
        SshAuthPreference::Agent => {
            "Uses SSH agent keys only and does not fall back to a password."
        }
        SshAuthPreference::Password => {
            "Asks for a password when connecting. Saving it stores the secret in the system credential store."
        }
        SshAuthPreference::PrivateKey => {
            "Uses the key file; the passphrase is asked when connecting and is not saved."
        }
        SshAuthPreference::KeyboardInteractive => {
            "Answers server challenge prompts; responses are always masked and never saved."
        }
    }
}

impl MetroDialogWindow {
    fn scan_serial_devices(&mut self, cx: &mut Context<Self>) {
        if self.serial_scanning {
            return;
        }
        self.serial_scanning = true;
        self.serial_scan_message = i18n("Scanning...").to_owned();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async { term_core::serial::available_devices() })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.serial_scanning = false;
                match result {
                    Ok(devices) => {
                        this.serial_scan_message = if devices.is_empty() {
                            i18n("No serial devices found; enter a path manually.").to_owned()
                        } else {
                            String::new()
                        };
                        this.serial_devices = devices;
                    }
                    Err(error) => {
                        this.serial_devices.clear();
                        this.serial_scan_message =
                            format!("{}: {error}", i18n("Device discovery failed"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Width the Authentication dropdown needs to show its longest option
    /// without clipping: a 12px label plus an 11px description per row.
    pub(in crate::shell) fn auth_popup_text_width(window: &Window) -> Pixels {
        let family = Workbench::ui_font_family(window);
        let measure = |text: &str, size: Pixels| -> f32 {
            let run = gpui::TextRun {
                len: text.len(),
                font: gpui::font(family.clone()),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            f32::from(
                window
                    .text_system()
                    .shape_line(text.to_owned().into(), size, &[run], None)
                    .width(),
            )
        };
        let label_size = term_ui::ui_text_size(12.0);
        let detail_size = term_ui::ui_text_size(11.0);
        let widest = SshAuthPreference::ALL
            .iter()
            .map(|choice| {
                measure(i18n(choice.label()), label_size)
                    + measure(i18n(choice.detail()), detail_size)
                    + 10.0
            })
            .fold(0.0_f32, f32::max);
        // Option horizontal padding (10px each side) plus room for the check
        // mark/indicator, the menu border and a little slack.
        px(widest.ceil() + 20.0 + 22.0 + 2.0)
    }

    // Shared compact text-field shell; the workbench retains editing and IME state.
    pub(in crate::shell) fn session_text_field(
        &self,
        focus: CaretFocus,
        id: &'static str,
        field: ActiveTextInput,
        value: String,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.session_text_field_with_placeholder(focus, id, field, value, "", ui, cx)
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::shell) fn session_text_field_with_placeholder(
        &self,
        focus: CaretFocus,
        id: &'static str,
        field: ActiveTextInput,
        value: String,
        placeholder: &str,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let wb = self.workbench.read(cx);
        let field_focused = wb.field_focused(focus, field);
        form_field_surface(
            div()
                .id(id)
                .relative()
                .min_w_0()
                .flex_shrink_0()
                .px(px(METRO_INPUT_INSET)),
            ui,
            field_focused,
        )
        .flex()
        .items_center()
        .overflow_hidden()
        .cursor_text()
        .text_size(term_ui::ui_text_size(12.0))
        .text_color(to_hsla(ui.ink))
        .h(px(METRO_COMPACT_FORM_HEIGHT))
            .when(field_focused, |el| {
                el.child(ime::anchor(cx.entity(), self.focus_handle.clone()))
            })
            .on_click(cx.listener(move |this, _, window, dcx| {
                this.session_popup = None;
                window.focus(&this.focus_handle, dcx);
                this.workbench.update(dcx, |wb, wcx| {
                    wb.commit_number_edit(wcx);
                    wb.active_input = field;
                    wb.reset_field_selection(field, &*wcx);
                    wb.reset_caret();
                    wcx.notify();
                });
            }))
            .child(wb.text_field(
                focus,
                field,
                value.clone(),
                if value.is_empty() && !field_focused {
                    placeholder.to_string()
                } else {
                    value.clone()
                },
                0,
                self.workbench.clone(),
                self.focus_handle.clone(),
            ))
    }

    /// Editable shell path with an embedded dropdown: typing picks a custom
    /// executable, the trailing chevron lists installed shells. An empty value
    /// uses the login shell.
    fn local_shell_field(
        &self,
        focus: CaretFocus,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> Select<String> {
        let wb = self.workbench.read(cx);
        let open = self.session_popup == Some(SessionPopup::Shell);
        let value = wb.draft_state.draft_session_host.clone();
        let field_focused = wb.field_focused(focus, ActiveTextInput::NewSessionHost);
        let mut choices = vec![(String::new(), i18n("Default shell ($SHELL)").to_owned())];
        choices.extend(
            available_local_shells()
                .into_iter()
                .map(|path| (path.clone(), path)),
        );
        let options: Vec<SelectOption<String>> = choices
            .into_iter()
            .map(|(value, label)| SelectOption::new(value, label))
            .collect();
        let dlg = cx.entity();
        let mut select = Select::new("ns-host", "", ui)
            .editable(true)
            .focused(field_focused)
            .open(open)
            .bounds_sink(self.session_shell_bounds.clone())
            .options(options)
            .selected_value(value.clone())
            .on_trigger_click(cx.listener(|this, _, _, dcx| {
                if this.session_popup == Some(SessionPopup::Shell) {
                    this.session_popup = None;
                } else {
                    this.session_popup = Some(SessionPopup::Shell);
                }
                dcx.notify();
                dcx.stop_propagation();
            }))
            .on_select(move |value: &String, _, cx| {
                let value = value.clone();
                dlg.update(cx, |dlg, dcx| {
                    dlg.session_popup = None;
                    dlg.workbench.update(dcx, |wb, wcx| {
                        let old = wb.draft_state.draft_session_host.text().clone();
                        if old != value {
                            wb.record_value_change(ValueField::NsHostSelect, ValueUndo::Text(old));
                        }
                        wb.draft_state.draft_session_host.set_text(value);
                        wb.active_input = ActiveTextInput::None;
                        wcx.notify();
                    });
                    dcx.notify();
                });
            });
        if field_focused {
            select = select.child(ime::anchor(cx.entity(), self.focus_handle.clone()));
        }
        select.child(wb.text_field(
            focus,
            ActiveTextInput::NewSessionHost,
            value.clone(),
            if value.is_empty() && !field_focused {
                i18n("Default shell ($SHELL)").to_string()
            } else {
                value.clone()
            },
            0,
            self.workbench.clone(),
            self.focus_handle.clone(),
        ))
    }

    /// Applies a transport-kind choice (host/port swap semantics included).
    /// Clicking the segmented control records the previous kind for
    /// Ctrl+Z (`record`); undo replay passes `false`.
    pub(in crate::shell) fn apply_draft_transport(
        &mut self,
        choice: TransportKind,
        record: bool,
        cx: &mut Context<Self>,
    ) {
        self.workbench.update(cx, |wb, wcx| {
            wb.commit_number_edit(wcx);
            if wb.draft_state.draft_transport != choice {
                if record {
                    let old = wb.draft_state.draft_transport;
                    wb.record_value_change(
                        ValueField::NsTransportSeg,
                        ValueUndo::Transport(old),
                    );
                }
                if wb.draft_state.draft_transport == TransportKind::Local { self.session_local_shell = wb.draft_state.draft_session_host.clone(); if wb.draft_state.editing_defaults { wb.draft_state.draft_default_shell.set_text(wb.draft_state.draft_session_host.clone()); } }
                else { self.session_remote_host = wb.draft_state.draft_session_host.clone(); }
                wb.draft_state.draft_session_host.set_text(if choice == TransportKind::Local { if wb.draft_state.editing_defaults { wb.draft_state.draft_default_shell.clone() } else { self.session_local_shell.clone() } } else { self.session_remote_host.clone() });
                if wb.draft_state.editing_defaults && wb.draft_state.draft_transport == TransportKind::Ssh { wb.draft_state.draft_default_ssh_port = wb.draft_state.draft_session_port; }
                if choice == TransportKind::Ssh { wb.draft_state.draft_session_port = if wb.draft_state.editing_defaults { wb.draft_state.draft_default_ssh_port } else { wb.default_ssh_port }; }
                if choice == TransportKind::Telnet { wb.draft_state.draft_session_port = 23; }
                wb.draft_state.draft_transport = choice;
                if choice != TransportKind::Ssh {
                    // SSH-only drafts must not leak into another transport.
                    wb.draft_state.draft_ssh_password.zeroize();
                    wb.draft_state.draft_ssh_jumps.clear();
                    if wb.proxy_state.draft_proxy_kind == ProxyKind::JumpHost {
                        wb.proxy_state.draft_proxy_kind = ProxyKind::None;
                    }
                }
                wb.active_input = ActiveTextInput::None;
            }
            wcx.notify();
        });
    }

    /// Editable TERM value with an embedded dropdown: typing picks a custom
    /// terminal type, the trailing chevron lists common ones. Empty uses the
    /// built-in `xterm-256color` default.
    fn term_field(
        &self,
        focus: CaretFocus,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> Select<String> {
        let wb = self.workbench.read(cx);
        let open = self.session_popup == Some(SessionPopup::Term);
        let value = wb.draft_state.draft_session_term.clone();
        let field_focused = wb.field_focused(focus, ActiveTextInput::NewSessionTerm);
        let mut choices = vec![(String::new(), i18n("Default (xterm-256color)").to_owned())];
        choices.extend(
            TERM_CHOICES
                .iter()
                .map(|term| ((*term).to_owned(), (*term).to_owned())),
        );
        let options: Vec<SelectOption<String>> = choices
            .into_iter()
            .map(|(value, label)| SelectOption::new(value, label))
            .collect();
        let dlg = cx.entity();
        let mut select = Select::new("ns-term", "", ui)
            .editable(true)
            .focused(field_focused)
            .open(open)
            .bounds_sink(self.session_term_bounds.clone())
            .options(options)
            .selected_value(value.clone())
            .on_trigger_click(cx.listener(|this, _, _, dcx| {
                if this.session_popup == Some(SessionPopup::Term) {
                    this.session_popup = None;
                } else {
                    this.session_popup = Some(SessionPopup::Term);
                }
                dcx.notify();
                dcx.stop_propagation();
            }))
            .on_select(move |value: &String, _, cx| {
                let value = value.clone();
                dlg.update(cx, |dlg, dcx| {
                    dlg.session_popup = None;
                    dlg.workbench.update(dcx, |wb, wcx| {
                        let old = wb.draft_state.draft_session_term.text().clone();
                        if old != value {
                            wb.record_value_change(ValueField::NsTermSelect, ValueUndo::Text(old));
                        }
                        wb.draft_state.draft_session_term.set_text(value);
                        wb.active_input = ActiveTextInput::None;
                        wcx.notify();
                    });
                    dcx.notify();
                });
            });
        if field_focused {
            select = select.child(ime::anchor(cx.entity(), self.focus_handle.clone()));
        }
        select.child(wb.text_field(
            focus,
            ActiveTextInput::NewSessionTerm,
            value.clone(),
            if value.is_empty() && !field_focused {
                i18n("Default (xterm-256color)").to_string()
            } else {
                value.clone()
            },
            0,
            self.workbench.clone(),
            self.focus_handle.clone(),
        ))
    }

    /// A dropdown-style field: the selected value plus a short right-aligned
    /// detail. The caller supplies the popup options and selection handler;
    /// this helper owns the trigger chrome and open/close bookkeeping.
    #[allow(clippy::too_many_arguments)]
    fn choice_field<V: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        ui: &UiTokens,
        value: &'static str,
        detail: &'static str,
        open: bool,
        bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        options: Vec<SelectOption<V>>,
        selected: V,
        popup_width: Option<f32>,
        on_select: impl Fn(&V, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Select<V> {
        let mut select = Select::new(id, i18n(value).to_owned(), ui)
            .open(open)
            .bounds_sink(bounds)
            .options(options)
            .selected_value(selected)
            .on_select(on_select)
            .on_trigger_click(cx.listener(move |this, _, _, dcx| {
                this.toggle_dialog_select(id, dcx);
            }));
        if !detail.is_empty() {
            select = select.detail(i18n(detail).to_owned());
        }
        if let Some(width) = popup_width {
            select = select.popup_width(width);
        }
        select
    }

    /// Open or close one of the connection form's choice dropdowns (`id`
    /// names the field), closing the others and seeding the highlight.
    fn toggle_dialog_select(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let open = match id {
            "ns-auth-select" => &mut self.auth_method_select_open,
            "ns-proxy-select" => &mut self.proxy_kind_select_open,
            "ns-jump-auth-select" => &mut self.jump_auth_select_open,
            _ => return,
        };
        *open = !*open;
        if *open {
            self.session_popup = None;
            self.agent_sound_select_open = false;
            self.terminal_colors_select_open = false;
            self.tunnel_session_select_open = false;
            self.jump_profile_select_open = false;
            let wb = self.workbench.read(cx);
            if id == "ns-auth-select" {
                self.auth_method_highlight = SshAuthPreference::ALL
                    .iter()
                    .position(|c| *c == wb.draft_state.draft_ssh_auth)
                    .unwrap_or(0);
                self.proxy_kind_select_open = false;
            } else if id == "ns-jump-auth-select" {
                self.jump_auth_highlight = SshAuthPreference::ALL
                    .iter()
                    .position(|c| *c == wb.draft_state.jump_auth)
                    .unwrap_or(0);
                self.jump_auth_select_open = true;
            } else {
                self.proxy_kind_highlight = ProxyKind::ALL
                    .iter()
                    .position(|c| *c == wb.proxy_state.draft_proxy_kind)
                    .unwrap_or(0);
                self.auth_method_select_open = false;
            }
        }
        cx.notify();
    }

    /// Popup options for an auth-preference style dropdown: label, muted
    /// detail, check on the current value, highlight on the keyboard row.
    fn auth_choice_options(
        selected: SshAuthPreference,
        highlighted: usize,
    ) -> Vec<SelectOption<SshAuthPreference>> {
        SshAuthPreference::ALL
            .into_iter()
            .enumerate()
            .map(|(i, choice)| {
                let mut option = SelectOption::new(choice, i18n(choice.label()).to_owned())
                    .detail(i18n(choice.detail()).to_owned())
                    .highlighted(i == highlighted);
                if choice == selected {
                    option = option.trailing(div().child("\u{2713}"));
                }
                option
            })
            .collect()
    }

    /// Masked password input for the connection form's password authentication.
    fn ssh_password_field(
        &self,
        focus: CaretFocus,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.masked_secret_field(
            focus,
            "ns-password",
            "ns-password-eye",
            ActiveTextInput::NewSessionPassword,
            i18n("Asked when connecting"),
            ui,
            cx,
        )
    }

    /// Masked password input for the custom jump-host popup.
    fn jump_password_field(
        &self,
        focus: CaretFocus,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        self.masked_secret_field(
            focus,
            "ns-jump-password",
            "ns-jump-password-eye",
            ActiveTextInput::JumpHostPassword,
            i18n("Asked when connecting"),
            ui,
            cx,
        )
    }

    /// A masked password field with a show/hide eye toggle. The secret lives in
    /// the workbench draft for `field` and is never persisted here.
    #[allow(clippy::too_many_arguments)]
    fn masked_secret_field(
        &self,
        focus: CaretFocus,
        id: &'static str,
        eye_id: &'static str,
        field: ActiveTextInput,
        placeholder: &'static str,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let wb = self.workbench.read(cx);
        let field_focused = wb.field_focused(focus, field);
        let value = wb.ime_text_for(field, &*cx).unwrap_or_default();
        let show = self.ssh_password_visible;
        passwd(
            id,
            eye_id,
            show,
            ui,
            field_focused,
            field_focused.then(|| ime::anchor(cx.entity(), self.focus_handle.clone()).into_any_element()),
            {
                if show {
                    wb.text_field(
                        focus,
                        field,
                        value.clone(),
                        value.clone(),
                        0,
                        self.workbench.clone(),
                        self.focus_handle.clone(),
                    )
                } else {
                    wb.masked_text_field(
                        focus,
                        field,
                        &value,
                        placeholder,
                        self.workbench.clone(),
                        self.focus_handle.clone(),
                    )
                }
                .flex_1()
                .min_w_0()
            },
            cx.listener(|this, _, _, cx| {
                this.ssh_password_visible = !this.ssh_password_visible;
                cx.notify();
                cx.stop_propagation();
            }),
        )
        .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, dcx| {
                    window.focus(&this.focus_handle, dcx);
                    this.workbench.update(dcx, |wb, wcx| {
                        wb.commit_number_edit(wcx);
                        wb.active_input = field;
                        wb.reset_field_selection(field, &*wcx);
                        if ev.click_count >= 2 {
                            let len = wb.ime_text_for(field, &*wcx).map_or(0, |text| text.len());
                            wb.set_field_selection(field, 0, len);
                        }
                        wb.reset_caret();
                        wcx.notify();
                    });
                    dcx.stop_propagation();
                }),
            )
    }

    /// Jump hosts chosen for this SSH session, in connection order. Rows are
    /// draggable to reorder and each can be removed; the input appends a new hop.
    fn render_jump_hosts_section(&self, ui: &UiTokens, cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let wb = self.workbench.read(cx);
        let hops = wb.draft_state.draft_ssh_jumps.clone();
        let profile_count = wb
            .explorer_tree(cx)
            .profiles
            .iter()
            .filter(|p| p.transport == TransportKind::Ssh)
            .count();
        let error = wb.status_message.starts_with("Invalid SSH jump");
        let count = hops.len();
        let row_bg = to_hsla(ui.control_bg);
        let row_line = to_hsla(ui.control_line);
        let row_ink = to_hsla(ui.ink);
        let row_muted = to_hsla(ui.muted);
        let drag_line = to_hsla(ui.control_focus);
        let ui_tokens = *ui;
        let rows: Vec<AnyElement> = hops
            .iter()
            .enumerate()
            .map(|(index, hop)| {
                let mut row = div()
                    .id(("ns-jump-row", index))
                    .h(px(28.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(8.0))
                    .bg(row_bg)
                    .border_1()
                    .border_color(row_line)
                    .text_size(term_ui::ui_text_size(12.0))
                    .text_color(row_ink)
                    .cursor_move()
                    .child(
                        div()
                            .w(px(18.0))
                            .flex_shrink_0()
                            .text_color(row_muted)
                            .child((index + 1).to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(jump_hop_label(hop)),
                    );
                // Drag to reorder within the list.
                row = row
                    .drag_over::<JumpHopDrag>(move |style, drag, _, _| {
                        if drag.index != index {
                            style.border_color(drag_line)
                        } else {
                            style
                        }
                    })
                    .on_drag(
                        JumpHopDrag {
                            index,
                            label: jump_hop_label(hop),
                            ui: ui_tokens,
                            cursor_offset: point(px(0.0), px(0.0)),
                            origin: gpui::WindowId::from(0),
                        },
                        |info: &JumpHopDrag, offset, window, cx| {
                            let mut preview = info.clone();
                            preview.cursor_offset = offset;
                            preview.origin = window.window_handle().window_id();
                            cx.new(|_| preview)
                        },
                    )
                    .on_drop(cx.listener(move |this, drag: &JumpHopDrag, _, dcx| {
                        dcx.stop_propagation();
                        this.workbench.update(dcx, |wb, wcx| {
                            wb.move_jump_host(drag.index, index);
                            wb.status_message.clear();
                            wcx.notify();
                        });
                    }));
                // Edit button: only custom hops are editable. Hops added from an
                // Explorer SSH profile mirror that profile, so they have none.
                if !hop.from_profile {
                    let edit_id = index;
                    row = row.child(
                        Button::new(("ns-jump-edit", edit_id), gpui::transparent_black(), gpui::transparent_black(), gpui::transparent_black(), gpui::transparent_black()).tab_stop(false).px(px(0.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .leading_icon(IconName::Rename, 12.0, row_muted)
                            .on_click(cx.listener(move |this, _, _, dcx| {
                                this.edit_jump_host(edit_id, dcx);
                            })),
                    );
                }
                // Remove button.
                let remove_id = index;
                row.child(
                    Button::new(("ns-jump-remove", remove_id), gpui::transparent_black(), gpui::transparent_black(), gpui::transparent_black(), gpui::transparent_black()).tab_stop(false).px(px(0.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .leading_icon(IconName::Close, 12.0, row_muted)
                        .on_click(cx.listener(move |this, _, _, dcx| {
                            this.workbench.update(dcx, |wb, wcx| {
                                wb.remove_jump_host(remove_id);
                                wb.status_message.clear();
                                wcx.notify();
                            });
                        })),
                )
                .into_any_element()
            })
            .collect();
        FormSection::new()
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .items_end()
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.0))
                        .child(FormField::new(ui).label(i18n("Add SSH jump host"))
                            .child({
                            let profiles = wb.ssh_explorer_profiles(cx);
                            let options: Vec<SelectOption<ConnectionProfile>> = profiles
                                .iter()
                                .enumerate()
                                .map(|(i, profile)| {
                                    let label = format!(
                                        "{} \u{b7} {}@{}:{}",
                                        profile.name,
                                        profile.username,
                                        profile.host,
                                        if profile.port == 0 { 22 } else { profile.port },
                                    );
                                    let mut option = SelectOption::new(profile.clone(), label)
                                        .highlighted(i == self.jump_profile_highlight);
                                    if wb.jump_profile_added(profile) {
                                        option = option.trailing(select_indicator(
                                            IconName::Check,
                                            14.0,
                                            to_hsla(ui.ink),
                                        ));
                                    }
                                    option
                                })
                                .collect();
                            let dlg = cx.entity();
                            Select::new(
                                "ns-jump-profile-select",
                                i18n(if profile_count == 0 {
                                    "No SSH profiles in Explorer"
                                } else {
                                    "Select SSH jump hosts\u{2026}"
                                })
                                .to_owned(),
                                ui,
                            )
                            .open(self.jump_profile_select_open)
                            .bounds_sink(self.jump_profile_select_bounds.clone())
                            .options(options)
                            .on_trigger_click(cx.listener(|this, _, window, dcx| {
                                this.toggle_jump_profile_select(window, dcx);
                            }))
                            // Multi-select: each click toggles this profile and the
                            // menu stays open so several hops can be added at once.
                            .on_select(move |profile: &ConnectionProfile, _, cx| {
                                let profile = profile.clone();
                                dlg.update(cx, |dlg, dcx| {
                                    dlg.workbench.update(dcx, |wb, wcx| {
                                        wb.record_value_change(ValueField::NsJumpProfileSelect, ValueUndo::Profile(profile.clone()));
                                        let result = wb.toggle_jump_host_from_profile(&profile);
                                        wb.status_message = result.err().unwrap_or_default();
                                        wcx.notify();
                                    });
                                    dcx.notify();
                                });
                            })
                        })))
                    .child(
                        Button::secondary("ns-jump-custom", ui)
                            .on_click(cx.listener(|this, _, _, dcx| {
                                this.open_jump_custom(dcx);
                            }))
                            .child(i18n("Custom…")),
                    ),
            )
            .child(FormHint::new(
                i18n("Tick Explorer SSH profiles in the dropdown to add several hops at once (tick again to remove), or choose Custom… to configure a hop in its own window. Explorer hops mirror their profile and cannot be edited here. Hops connect in order; drag to reorder. Each hop confirms its host key and asks for credentials. Maximum 8."),
                ui,
            ))
            // Chosen hops live in a grouped box below the add controls.
            .child(term_ui::Fieldset::new(i18n("Jump hosts"), ui).child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .when(count == 0, |el| {
                        el.child(
                            div()
                                .text_size(term_ui::ui_text_size(11.0))
                                .text_color(to_hsla(ui.muted))
                                .child(i18n("No jump hosts; connect directly.")),
                        )
                    })
                    .children(rows),
            ))
            .when(error, |el| {
                el.child(FormHint::new(
                    i18n("Invalid SSH jump route"),
                    ui,
                ))
            })
    }

    /// Open the custom jump-host form as its own dialog window. The session
    /// form stays suspended underneath and is restored when this window closes.
    fn open_jump_custom(&mut self, cx: &mut Context<Self>) {
        self.workbench.update(cx, |wb, wcx| {
            // A freshly opened form is always in add mode with no typed secret.
            wb.clear_jump_form();
            wb.status_message.clear();
            wb.open_jump_host_window(wcx);
        });
    }

    /// Open the custom form pre-filled with an existing hop so it can be edited.
    fn edit_jump_host(&mut self, index: usize, cx: &mut Context<Self>) {
        self.workbench.update(cx, |wb, wcx| {
            wb.load_jump_form(index);
            wb.status_message.clear();
            wb.open_jump_host_window(wcx);
        });
    }

    /// Body of the custom jump-host dialog: user/port, host, authentication and
    /// the fields it implies, then Cancel / Add.
    pub(in crate::shell) fn render_jump_host_body(
        &self,
        focus: CaretFocus,
        ui: &UiTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (user, host, port, auth, identity_file, error) = {
            let wb = self.workbench.read(cx);
            (
                wb.draft_state.jump_user.clone(),
                wb.draft_state.jump_host.clone(),
                wb.draft_state.jump_port.clone(),
                wb.draft_state.jump_auth,
                wb.draft_state.jump_identity_file.clone(),
                wb.status_message.clone(),
            )
        };
        let label = |text: &'static str| FormLabel::new(i18n(text), ui);
        Dialog::new(ui)
            .padded()
            .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(label("User"))
                            .child(self.session_text_field(
                                focus,
                                "ns-jump-user",
                                ActiveTextInput::JumpHostUser,
                                user,
                                ui,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .items_end()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(label("Host"))
                                    .child(self.session_text_field_with_placeholder(
                                        focus,
                                        "ns-jump-host",
                                        ActiveTextInput::JumpHostHost,
                                        host,
                                        "host.example.com",
                                        ui,
                                        cx,
                                    )),
                            )
                            .child(
                                div()
                                    .w(px(96.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(label("Port"))
                                    .child(self.session_text_field_with_placeholder(
                                        focus,
                                        "ns-jump-port",
                                        ActiveTextInput::JumpHostPort,
                                        port,
                                        "22",
                                        ui,
                                        cx,
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(label("Authentication"))
                            .child(self.choice_field(
                                "ns-jump-auth-select",
                                ui,
                                auth.label(),
                                auth.detail(),
                                self.jump_auth_select_open,
                                self.jump_auth_select_bounds.clone(),
                                Self::auth_choice_options(auth, self.jump_auth_highlight),
                                auth,
                                if self.jump_auth_select_open {
                                    Some(f32::from(Self::auth_popup_text_width(window)))
                                } else {
                                    None
                                },
                                {
                                    let dlg = cx.entity();
                                    move |choice: &SshAuthPreference, _, cx| {
                                        let choice = choice.clone();
                                        dlg.update(cx, |dlg, dcx| {
                                            dlg.jump_auth_select_open = false;
                                            dlg.workbench.update(dcx, |wb, wcx| {
                                                let old = wb.draft_state.jump_auth;
                                                if old != choice {
                                                    wb.record_value_change(ValueField::NsJumpAuthSelect, ValueUndo::Auth(old));
                                                }
                                                wb.draft_state.jump_auth = choice;
                                                if choice != SshAuthPreference::Password {
                                                    wb.draft_state.jump_password.zeroize();
                                                    wb.draft_state.jump_remember_password = false;
                                                }
                                                if !matches!(
                                                    choice,
                                                    SshAuthPreference::Auto
                                                        | SshAuthPreference::PrivateKey
                                                ) {
                                                    wb.draft_state.jump_identity_file.clear();
                                                }
                                                wcx.notify();
                                            });
                                            dcx.notify();
                                        });
                                    }
                                },
                                cx,
                            ))
                            .when(auth == SshAuthPreference::Password, |el| {
                                el.child(label("Password"))
                                    .child(self.jump_password_field(focus, ui, cx))
                            })
                            .when(
                                matches!(
                                    auth,
                                    SshAuthPreference::Auto | SshAuthPreference::PrivateKey
                                ),
                                |el| {
                                    el.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(label("Private key file"))
                                            .child(self.session_text_field_with_placeholder(
                                                focus,
                                                "ns-jump-key-path",
                                                ActiveTextInput::JumpHostIdentityFile,
                                                identity_file,
                                                "~/.ssh/id_ed25519 (optional)",
                                                ui,
                                                cx,
                                            )),
                                    )
                                },
                            ),
                    )
                    .when(!error.is_empty(), |el| {
                        el.child(
                            div()
                                .text_size(term_ui::ui_text_size(11.0))
                                .text_color(to_hsla(ui.ink))
                                .child(error),
                        )
                    })
            .footer(
                DialogFooter::new(ui)
                    .child(
                        Button::secondary("jump-custom-cancel", ui)
                            .on_click(
                                cx.listener(|this, _, window, dcx| this.close_self(window, dcx)),
                            )
                            .child(i18n("Cancel")),
                    )
                    .child(
                        Button::primary("jump-custom-add", ui)
                            .on_click(cx.listener(|this, _, window, dcx| {
                                let result = this.workbench.update(dcx, |wb, wcx| {
                                    let result = wb.add_jump_host_from_form();
                                    wb.status_message =
                                        result.as_ref().err().cloned().unwrap_or_default();
                                    wcx.notify();
                                    result
                                });
                                if result.is_ok() {
                                    this.close_self(window, dcx);
                                } else {
                                    dcx.notify();
                                }
                            }))
                            .child(i18n(
                                if self
                                    .workbench
                                    .read(cx)
                                    .draft_state
                                    .editing_jump_index
                                    .is_some()
                                {
                                    "Save"
                                } else {
                                    "Add"
                                },
                            )),
                    ),
            )
    }

    /// Open/close the Explorer SSH-profile picker used to add jump hosts.
    fn toggle_jump_profile_select(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.workbench.read(cx).ssh_explorer_profiles(cx).is_empty() {
            return;
        }
        self.jump_profile_select_open = !self.jump_profile_select_open;
        if self.jump_profile_select_open {
            self.session_popup = None;
            self.agent_sound_select_open = false;
            self.terminal_colors_select_open = false;
            self.tunnel_session_select_open = false;
            self.auth_method_select_open = false;
            self.proxy_kind_select_open = false;
            self.jump_profile_highlight = 0;
        }
        cx.notify();
    }

    /// Proxy host/port/credentials form shared by the SSH and Telnet/RawTcp
    /// "via proxy" variants of the new-session dialog.
    fn render_proxy_credentials_fields(
        &self,
        focus: CaretFocus,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let wb = self.workbench.read(cx);
        let proxy_host = wb.proxy_state.draft_proxy_host.clone();
        let proxy_username = wb.proxy_state.draft_proxy_username.clone();
        let proxy_port = wb.proxy_state.draft_proxy_port;
        let proxy_remember = wb.draft_session_proxy_remember;
        let proxy_testing = self.proxy_testing;
        let proxy_test_message = self.proxy_test_message.clone();
        let invalid_proxy = wb.status_message == "Proxy host cannot be empty";
        FormSection::new()
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(FormField::new(ui).label(i18n("Proxy host"))
                                .when(invalid_proxy, |el| el.error(i18n("Proxy host cannot be empty")))
                                .child(self.session_text_field(
                                    focus,
                                    "ns-proxy-host",
                                    ActiveTextInput::NewSessionProxyHost,
                                    proxy_host.clone(),
                                    ui,
                                    cx,
                                ))),
                    )
                    .child(
                        div()
                            .w(px(120.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(FormField::new(ui).label(i18n("Proxy port"))
                                .child(self.render_dialog_number_input(
                                focus,
                                "ns-proxy-port",
                                120.0,
                                METRO_COMPACT_FORM_HEIGHT,
                                proxy_port.to_string(),
                                None,
                                proxy_port <= 1,
                                proxy_port == u16::MAX,
                                ui,
                                |wb, delta, wcx| {
                                    wb.proxy_state.draft_proxy_port =
                                        (i32::from(wb.proxy_state.draft_proxy_port) + delta)
                                            .clamp(1, 65535)
                                            as u16;
                                    wcx.notify();
                                },
                                cx,
                            ))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(FormField::new(ui).label(i18n("Proxy username (optional)"))
                                .child(self.session_text_field(
                                    focus,
                                    "ns-proxy-user",
                                    ActiveTextInput::NewSessionProxyUser,
                                    proxy_username.clone(),
                                    ui,
                                    cx,
                                ))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(FormField::new(ui).label(i18n("Proxy password (optional)"))
                                .child(self.proxy_test_password_field(focus, ui, cx))),
                    ),
            )
            .child(
                Checkbox::new(
                    "ns-remember-proxy-password",
                    proxy_remember,
                    i18n("Remember password (stored securely)"),
                    ui,
                )
                .on_click(cx.listener(|this, _, _, dcx| {
                    this.workbench.update(dcx, |wb, wcx| {
                        let old = wb.draft_session_proxy_remember;
                        wb.record_value_change(ValueField::NsRememberProxyPassword, ValueUndo::Bool(old));
                        wb.draft_session_proxy_remember = !old;
                        wcx.notify();
                    });
                })),
            )
            .child(
                Button::secondary("ns-proxy-test", ui)
                    .on_click(cx.listener(|this, _, _, cx| this.test_proxy(cx)))
                    .child(i18n(if proxy_testing {
                        "Testing..."
                    } else {
                        "Test proxy"
                    })),
            )
            .when(!proxy_test_message.is_empty(), |el| {
                el.child(FormHint::new(proxy_test_message.clone(), ui))
            })
    }

    pub(in crate::shell) fn render_new_session_body(
        &self,
        focus: CaretFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let wb = self.workbench.read(cx);
        let ui = wb.theme.ui;
        let tk = wb.draft_state.draft_transport;
        let editing = wb.draft_state.editing_profile_id.is_some()
            || wb.draft_state.editing_defaults
            || wb.draft_state.saving_as_profile.is_some();
        let editing_defaults = wb.draft_state.editing_defaults;
        let invalid_name = wb.status_message == "Session name cannot be empty";
        let folder_label = if wb.draft_state.draft_parent_folder.is_some() {
            wb.explorer_folder_chain(cx, wb.draft_state.draft_parent_folder.as_deref())
                .join(" › ")
        } else {
            i18n("Top level").to_owned()
        };
        let draft_name = wb.draft_state.draft_session_name.clone();
        let draft_host = wb.draft_state.draft_session_host.clone();
        let draft_user = wb.draft_state.draft_session_user.clone();
        let draft_identity_file = wb.draft_state.draft_identity_file.clone();
        let draft_default_shell = wb.draft_state.draft_default_shell.clone();
        let draft_default_ssh_port = wb.draft_state.draft_default_ssh_port;
        let draft_port = wb.draft_state.draft_session_port;
        let draft_local_echo = wb.draft_state.draft_local_echo;
        let draft_sftp_enabled = wb.draft_state.draft_sftp_enabled;
        let draft_ssh_auth = wb.draft_state.draft_ssh_auth;
        let proxy_kind = wb.proxy_state.draft_proxy_kind;
        let proxy_testing = self.proxy_testing;
        let proxy_test_message = self.proxy_test_message.clone();
        let validation_error = if wb.status_message.starts_with("Invalid session:")
            || wb.status_message.starts_with("Invalid SSH jump route:")
        {
            Some(wb.status_message.clone())
        } else {
            None
        };
        let serial = wb.draft_state.draft_serial.clone();
        let serial_devices = self.serial_devices.clone();
        let serial_scan_message = self.serial_scan_message.clone();
        let serial_scanning = self.serial_scanning;
        let draft_folder = wb.draft_state.draft_parent_folder.clone();
        let popup = self.session_popup;
        Dialog::new(&ui)
            .scroll("new-session-scroll")
                    .when(editing_defaults, |el| el.child(FormHint::new(i18n("Defaults prefill new sessions; host and username may be left blank. The template never stores passwords."), &ui)))
                    .track_scroll(&self.scroll_handle)
                    .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                        this.dismiss_dialog_select_popups(cx);
                    }))
                    .child(SegmentedGroup::new(&ui).children([
                        TransportKind::Ssh, TransportKind::Telnet, TransportKind::RawTcp, TransportKind::Serial, TransportKind::Local
                    ].into_iter().enumerate().map(|(i, choice)| {
                        SegmentedOption::new(("new-sess-tk", i), tk == choice, true, &ui)
                            .on_click(cx.listener(move |this, _, _, dcx| {
                                this.session_popup = None;
                                this.apply_draft_transport(choice, true, dcx);
                            })).child(choice.badge())
                    })))
                    .child(FormField::new(&ui).label(i18n("Label"))
                        .child(self.session_text_field(focus, "ns-name", ActiveTextInput::NewSessionName, draft_name.clone(), &ui, cx)))
                    .child(FormSection::new()
                        .child(div().flex().gap(px(10.0)).items_start()
                            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.0))
                                .child(FormField::new(&ui).label(i18n(match tk {
                                    TransportKind::Local => "Shell", TransportKind::Serial => "Device", _ => "Host",
                                }))
                                    .child(div().relative().flex().flex_1().min_w_0()
                                        .child(if tk == TransportKind::Local {
                                            self.local_shell_field(focus, &ui, cx).flex_1().into_any_element()
                                        } else {
                                            self.session_text_field(focus, "ns-host", ActiveTextInput::NewSessionHost, draft_host.clone(), &ui, cx).flex_1().into_any_element()
                                        }))))
                            .when(matches!(tk, TransportKind::Ssh | TransportKind::Telnet | TransportKind::RawTcp), |el| el.child(
                                div().w(px(120.0)).flex().flex_col().gap(px(4.0))
                                    .child(FormField::new(&ui).label(i18n("Port"))
                                        .child(self.render_dialog_number_input(focus, "ns-port", 120.0, METRO_COMPACT_FORM_HEIGHT,
                                        draft_port.to_string(), None, draft_port <= 1, draft_port == u16::MAX,
                                        &ui,
                                        |wb, delta, wcx| { wb.draft_state.draft_session_port = (i32::from(wb.draft_state.draft_session_port)+delta).clamp(1, i32::from(u16::MAX)) as u16; wcx.notify(); }, cx)))))
                        )
                        .when(tk == TransportKind::Local, |el| el.child(FormHint::new(i18n("Leave blank to use the default shell; enter a path or choose an installed shell."), &ui))))
                    .when(matches!(tk, TransportKind::Local | TransportKind::Ssh | TransportKind::Telnet), |el| el.child(FormField::new(&ui).label(i18n("TERM"))
                        .hint(i18n("Terminal type passed as TERM; leave blank for xterm-256color. Type a value or choose one."))
                        .child(div().relative().flex().items_center()
                            .child(self.term_field(focus, &ui, cx).flex_1()))))
                    .when(tk == TransportKind::Serial, |el| el.child(FormSection::new()
                        .child(Button::secondary("ns-scan-serial", &ui)
                            .on_click(cx.listener(|this, _, _, cx| this.scan_serial_devices(cx)))
                            .child(i18n(if serial_scanning { "Scanning..." } else { "Discover serial devices" })))
                        .when(!serial_scan_message.is_empty(), |el| el.child(FormHint::new(serial_scan_message, &ui)))
                        .children(serial_devices.into_iter().take(32).enumerate().map(|(i, device)| {
                            let chosen = device.clone();
                            SegmentedOption::new(("ns-device", i), draft_host == device, true, &ui)
                                .on_click(cx.listener(move |this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_session_host.text().clone(); if old != chosen { wb.record_value_change(ValueField::NsSerialDeviceSeg, ValueUndo::Text(old)); } wb.draft_state.draft_session_host.set_text(chosen.clone()); wb.reset_caret(); wcx.notify(); })))
                                .child(device)
                        }))))
                    .when(tk == TransportKind::Serial, |el| el.child(FormField::new(&ui).label(i18n("Baud rate"))
                        .child(self.render_dialog_number_input(focus, "ns-baud", 120.0, METRO_COMPACT_FORM_HEIGHT,
                            serial.baud_rate.to_string(), None, serial.baud_rate <= 1, serial.baud_rate >= 4_000_000,
                            &ui,
                            |wb, delta, wcx| { wb.draft_state.draft_serial.baud_rate = (i64::from(wb.draft_state.draft_serial.baud_rate) + i64::from(delta) * 1200).clamp(1, 4_000_000) as u32; wcx.notify(); }, cx))))
                    .when(tk == TransportKind::Serial, |el| el.child(FormField::new(&ui).label(i18n("Data bits"))
                        .child(SegmentedGroup::new(&ui).children([
                            (SerialDataBits::Five, "5"), (SerialDataBits::Six, "6"), (SerialDataBits::Seven, "7"), (SerialDataBits::Eight, "8"),
                        ].into_iter().enumerate().map(|(i, (choice, label))| SegmentedOption::new(("ns-bits", i), serial.data_bits == choice, true, &ui)
                            .on_click(cx.listener(move |this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_serial.data_bits; if old != choice { wb.record_value_change(ValueField::NsSerialDataBits, ValueUndo::SerialBits(old)); wb.draft_state.draft_serial.data_bits = choice; } wcx.notify(); }))).child(label))))))
                    .when(tk == TransportKind::Serial, |el| el.child(FormField::new(&ui).label(i18n("Parity"))
                        .child(SegmentedGroup::new(&ui).children([
                            (SerialParity::None, "None"), (SerialParity::Odd, "Odd"), (SerialParity::Even, "Even"),
                        ].into_iter().enumerate().map(|(i, (choice, label))| SegmentedOption::new(("ns-parity", i), serial.parity == choice, true, &ui)
                            .on_click(cx.listener(move |this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_serial.parity; if old != choice { wb.record_value_change(ValueField::NsSerialParity, ValueUndo::SerialParity(old)); wb.draft_state.draft_serial.parity = choice; } wcx.notify(); }))).child(i18n(label)))))))
                    .when(tk == TransportKind::Serial, |el| el.child(FormField::new(&ui).label(i18n("Stop bits"))
                        .child(SegmentedGroup::new(&ui).children([
                            (SerialStopBits::One, "1"), (SerialStopBits::Two, "2"),
                        ].into_iter().enumerate().map(|(i, (choice, label))| SegmentedOption::new(("ns-stop", i), serial.stop_bits == choice, true, &ui)
                            .on_click(cx.listener(move |this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_serial.stop_bits; if old != choice { wb.record_value_change(ValueField::NsSerialStopBits, ValueUndo::SerialStop(old)); wb.draft_state.draft_serial.stop_bits = choice; } wcx.notify(); }))).child(label))))))
                    .when(tk == TransportKind::Serial, |el| el.child(FormField::new(&ui).label(i18n("Flow control"))
                        .child(SegmentedGroup::new(&ui).children([
                            (SerialFlowControl::None, "None"), (SerialFlowControl::Software, "Software"), (SerialFlowControl::Hardware, "Hardware"),
                        ].into_iter().enumerate().map(|(i, (choice, label))| SegmentedOption::new(("ns-flow", i), serial.flow_control == choice, true, &ui)
                            .on_click(cx.listener(move |this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_serial.flow_control; if old != choice { wb.record_value_change(ValueField::NsSerialFlow, ValueUndo::SerialFlow(old)); wb.draft_state.draft_serial.flow_control = choice; } wcx.notify(); }))).child(i18n(label)))))))
                    .when(!matches!(tk, TransportKind::Local), |el| el.child(FormSection::new()
                        .child(div().flex().gap(px(10.0)).items_start()
                            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.0))
                                .child(FormField::new(&ui).label(i18n("Username"))
                                    .child(self.session_text_field(focus, "ns-user", ActiveTextInput::NewSessionUser, draft_user.clone(), &ui, cx))))
                            .child(div().flex_1().min_w_0().flex().flex_col().gap(px(4.0))
                                .child(FormField::new(&ui).label(i18n("Authentication")).hint(i18n(ssh_auth_hint(draft_ssh_auth)))
                                    .child(self.choice_field(
                                    "ns-auth-select",
                                    &ui,
                                    draft_ssh_auth.label(),
                                    draft_ssh_auth.detail(),
                                    self.auth_method_select_open,
                                    self.auth_method_select_bounds.clone(),
                                    Self::auth_choice_options(
                                        draft_ssh_auth,
                                        self.auth_method_highlight,
                                    ),
                                    draft_ssh_auth,
                                    if self.auth_method_select_open {
                                        Some(f32::from(Self::auth_popup_text_width(window)))
                                    } else {
                                        None
                                    },
                                    {
                                        let dlg = cx.entity();
                                        move |choice: &SshAuthPreference, _, cx| {
                                            let choice = choice.clone();
                                            dlg.update(cx, |dlg, dcx| {
                                                dlg.auth_method_select_open = false;
                                                dlg.workbench.update(dcx, |wb, wcx| {
                                                    let old = wb.draft_state.draft_ssh_auth;
                                                    if old != choice {
                                                        wb.record_value_change(ValueField::NsAuthSelect, ValueUndo::Auth(old));
                                                    }
                                                    wb.set_draft_ssh_auth(choice);
                                                    wcx.notify();
                                                });
                                                dcx.notify();
                                            });
                                        }
                                    },
                                    cx,
                                )))))
                        .when(draft_ssh_auth == SshAuthPreference::Password, |el| el
                            .child(FormField::new(&ui).label(i18n("Password"))
                                .child(self.ssh_password_field(focus, &ui, cx))))
                        .when(matches!(draft_ssh_auth, SshAuthPreference::Auto | SshAuthPreference::PrivateKey), |el| el
                            .child(FormField::new(&ui).label(i18n("Private key file"))
                                .child(self.session_text_field_with_placeholder(
                                    focus,
                                    "ns-key-path",
                                    ActiveTextInput::NewSessionIdentityFile,
                                    draft_identity_file,
                                    "~/.ssh/id_ed25519 (optional)",
                                    &ui,
                                    cx,
                                ))))))
                    .when(tk == TransportKind::Ssh, |el| el
                        .child(FormField::new(&ui).label(i18n("Proxy"))
                            .child(self.choice_field(
                                "ns-proxy-select",
                                &ui,
                                proxy_kind.label(),
                                proxy_kind.detail(),
                                self.proxy_kind_select_open,
                                self.proxy_kind_select_bounds.clone(),
                                ProxyKind::ALL
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, choice)| {
                                        let mut option = SelectOption::new(
                                            choice,
                                            i18n(choice.label()).to_owned(),
                                        )
                                        .detail(i18n(choice.detail()).to_owned())
                                        .highlighted(i == self.proxy_kind_highlight);
                                        if choice == proxy_kind {
                                            option = option
                                                .trailing(div().child("\u{2713}"));
                                        }
                                        option
                                    })
                                    .collect(),
                                proxy_kind,
                                None,
                                {
                                    let dlg = cx.entity();
                                    move |choice: &ProxyKind, _, cx| {
                                        let choice = choice.clone();
                                        dlg.update(cx, |dlg, dcx| {
                                            dlg.proxy_kind_select_open = false;
                                            dlg.workbench.update(dcx, |wb, wcx| {
                                                wb.commit_number_edit(wcx);
                                                let old = wb.proxy_state.draft_proxy_kind;
                                                if old != choice {
                                                    wb.record_value_change(ValueField::NsProxyKindSelect, ValueUndo::ProxyKind(old));
                                                }
                                                wb.set_draft_proxy_kind(choice);
                                                wcx.notify();
                                            });
                                            dcx.notify();
                                        });
                                    }
                                },
                                cx,
                            ))
                            .child(FormHint::new(i18n(match proxy_kind {
                                ProxyKind::Global => "Global proxy credentials are read from the system credential store. Credentials are plaintext to the proxy; destination DNS is resolved there.",
                                ProxyKind::JumpHost => "Each hop is an SSH session: it confirms its host key and asks for credentials. Hops connect in order.",
                                _ => "Proxy password is requested per connection and is not saved. Credentials are plaintext to the proxy; destination DNS is resolved there.",
                            }), &ui))))
                    .when(tk == TransportKind::Ssh && proxy_kind == ProxyKind::JumpHost, |el| el
                        .child(self.render_jump_hosts_section(&ui, cx)))
                    .when(tk == TransportKind::Ssh && matches!(proxy_kind, ProxyKind::Socks5 | ProxyKind::HttpConnect), |el| el
                        .child(self.render_proxy_credentials_fields(focus, &ui, cx)))
                    .when(tk == TransportKind::Ssh && proxy_kind == ProxyKind::Global, |el| el
                        .child(FormField::new(&ui)
                            .when(!proxy_test_message.is_empty(), |el| el.hint(proxy_test_message.clone()))
                            .child(Button::secondary("ns-proxy-test", &ui)
                                .on_click(cx.listener(|this, _, _, cx| this.test_proxy(cx)))
                                .child(i18n(if proxy_testing { "Testing..." } else { "Test proxy" })))))
                    .when(matches!(tk, TransportKind::Telnet | TransportKind::RawTcp), |el| el.child(FormField::new(&ui).label(i18n("Proxy"))
                        .child(SegmentedGroup::new(&ui).children([
                            (ProxyKind::None, "None"), (ProxyKind::Global, "Global"), (ProxyKind::Socks5, "SOCKS5"), (ProxyKind::HttpConnect, "HTTP CONNECT"),
                        ].into_iter().enumerate().map(|(i, (choice, label))| SegmentedOption::new(("ns-proxy-kind", i), proxy_kind == choice, true, &ui)
                            .on_click(cx.listener(move |this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| {
                                wb.commit_number_edit(wcx);
                                let old = wb.proxy_state.draft_proxy_kind;
                                if old != choice {
                                    wb.record_value_change(ValueField::NsProxyKindSeg, ValueUndo::ProxyKind(old));
                                    wb.set_draft_proxy_kind(choice);
                                }
                                wcx.notify();
                            }))).child(label))))
                        .hint(i18n(if proxy_kind == ProxyKind::Global { "Global proxy credentials are read from the system credential store. Credentials are plaintext to the proxy; destination DNS is resolved there." } else { "Proxy password is requested per connection and is not saved. Credentials are plaintext to the proxy; destination DNS is resolved there." }))))
                    .when(matches!(tk, TransportKind::Telnet | TransportKind::RawTcp) && matches!(proxy_kind, ProxyKind::Socks5 | ProxyKind::HttpConnect), |el| el
                        .child(self.render_proxy_credentials_fields(focus, &ui, cx)))
                    .when(matches!(tk, TransportKind::Telnet | TransportKind::RawTcp) && proxy_kind == ProxyKind::Global, |el| el
                        .child(FormField::new(&ui)
                            .when(!proxy_test_message.is_empty(), |el| el.hint(proxy_test_message.clone()))
                            .child(Button::secondary("ns-proxy-test", &ui)
                                .on_click(cx.listener(|this, _, _, cx| this.test_proxy(cx)))
                                .child(i18n(if proxy_testing { "Testing..." } else { "Test proxy" })))))
                    .when(editing_defaults && tk != TransportKind::Local, |el| el.child(FormField::new(&ui).label(i18n("Default local shell"))
                        .child(self.session_text_field(focus, "ns-default-shell", ActiveTextInput::NewSessionDefaultShell, draft_default_shell, &ui, cx)))
                    .when(editing_defaults && tk != TransportKind::Ssh, |el| el.child(FormField::new(&ui).label(i18n("Default SSH port"))
                        .child(self.render_dialog_number_input(focus, "ns-default-ssh-port", 96.0, METRO_COMPACT_FORM_HEIGHT,
                            draft_default_ssh_port.to_string(), None, draft_default_ssh_port <= 1, draft_default_ssh_port == u16::MAX,
                            &ui,
                            |wb, delta, wcx| { wb.draft_state.draft_default_ssh_port = (i32::from(wb.draft_state.draft_default_ssh_port) + delta).clamp(1, 65535) as u16; wcx.notify(); }, cx))))
                    .when(matches!(tk, TransportKind::RawTcp | TransportKind::Telnet | TransportKind::Serial), |el| el.child(
                        Checkbox::new("ns-local-echo", draft_local_echo, i18n("Local echo"), &ui)
                            .on_click(cx.listener(|this, _, _, dcx| {
                                this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_local_echo; wb.record_value_change(ValueField::NsLocalEcho, ValueUndo::Bool(old)); wb.draft_state.draft_local_echo = !old; wcx.notify(); });
                            }))))
                    .when(tk == TransportKind::Ssh, |el| el.child(
                        Checkbox::new("ns-sftp-enabled", draft_sftp_enabled, i18n("Enable SFTP file browser"), &ui)
                            .on_click(cx.listener(|this, _, _, dcx| {
                                this.workbench.update(dcx, |wb, wcx| { let old = wb.draft_state.draft_sftp_enabled; wb.record_value_change(ValueField::NsSftpEnabled, ValueUndo::Bool(old)); wb.draft_state.draft_sftp_enabled = !old; wcx.notify(); });
                            }))))
                    .child(FormField::new(&ui).label(i18n("Folder"))
                        .child({
                            let folder_open = popup == Some(SessionPopup::Folder);
                            let folder_rows: Vec<AnyElement> = if folder_open {
                                self.workbench.read(cx).explorer_picker_rows(cx, &self.folder_picker_folded)
                                    .into_iter()
                                    .map(|row| {
                                        let is_selected = row.id == draft_folder;
                                        self.render_folder_picker_row(row, is_selected, &ui, cx)
                                            .into_any_element()
                                    })
                                    .collect()
                            } else {
                                Vec::new()
                            };
                            let folder_count = folder_rows.len();
                            Select::<String>::new("ns-folder-select", "", &ui)
                                .open(folder_open)
                                .fixed_indicator(IconName::ChevronDown)
                                .bounds_sink(self.session_folder_bounds.clone())
                                .scroll_state(SelectScrollState::new(
                                    self.folder_picker_scroll.clone(),
                                ))
                                .custom_rows(folder_rows, folder_count)
                                .on_trigger_click(cx.listener(|this, _, window, cx| {
                                    if this.session_popup == Some(SessionPopup::Folder) {
                                        this.session_popup = None;
                                        cx.notify();
                                    } else {
                                        this.open_folder_picker(window, cx);
                                    }
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_1()
                                        .min_w_0()
                                        .items_center()
                                        .gap(px(METRO_INPUT_ICON_GAP))
                                        .child(
                                            create_icon(
                                                if draft_folder.is_some() {
                                                    IconName::Folder
                                                } else {
                                                    IconName::Home
                                                },
                                                14.0,
                                                to_hsla(ui.muted),
                                            )
                                            .flex_shrink_0(),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .child(folder_label),
                                        ),
                                )
                        })))
                    .child(FormPreview::new(&ui).child(FormHint::new(i18n(match tk {
                        TransportKind::Local => "Opens a shell on this machine in a native pseudo terminal.",
                        TransportKind::Ssh => "SSH uses agent, password, private key or keyboard-interactive. Connect directly, through a proxy, or via SSH jump hosts.",
                        TransportKind::Serial => "Serial devices may require operating system permissions. Device discovery can be incomplete; paths can be entered manually.",
                        TransportKind::RawTcp => "TCP connects directly or through a SOCKS5 or HTTP CONNECT proxy.",
                        TransportKind::Telnet => "Telnet is unencrypted. Server echo suppresses local echo. SOCKS5 and HTTP CONNECT proxies are available.",
                    }), &ui)))
                    .when(invalid_name, |el| el.child(FormHint::new(i18n("Session name cannot be empty"), &ui)))
                    .when_some(validation_error, |el, error| el.child(FormHint::new(i18n(&error).to_owned(), &ui)))
                .scrollbar(self.render_dialog_scrollbar(&ui, cx))
            .footer(DialogFooter::new(&ui)
                .child(Button::secondary("ns-cancel", &ui).on_click(cx.listener(|this, _, window, dcx| this.close_self(window, dcx))).child(i18n("Cancel")))
                .child(Button::primary("ns-create", &ui).on_click(cx.listener(|this, _, _, dcx| {
                    this.workbench.update(dcx, |wb, wcx| { wb.commit_number_edit(wcx); wb.submit_new_session_draft(wcx); });
                })).child(i18n(if editing { "Save" } else { "Save and connect" }))
                    .trailing_icon(IconName::ArrowRight, 14.0, to_hsla(ui.primary_button_ink))))
    }
}
