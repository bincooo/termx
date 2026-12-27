//! 对话框窗口的键盘事件处理。

use super::*;

impl MetroDialogWindow {
    pub(in crate::shell) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        // Ctrl+Z / Ctrl+Shift+Z for dialog-owned value fields (transport
        // segmented, focus choices/show-dialog): their setters live on
        // this window, so pop the Workbench-side history here (with the
        // current value for the opposite stack) and apply locally. All
        // other value fields fall through to
        // `Workbench::handle_text_input_key`.
        if term_ui::event::is_undo_key(ks) || term_ui::event::is_redo_key(ks) {
            let redo = term_ui::event::is_redo_key(ks);
            match self.workbench.read(cx).active_value {
                Some(ValueField::NsTransportSeg) => {
                    let current = ValueUndo::Transport(
                        self.workbench.read(cx).draft_state.draft_transport,
                    );
                    let old = self.workbench.update(cx, |wb, _| {
                        if redo {
                            wb.take_active_value_redo_with(current)
                        } else {
                            wb.take_active_value_undo_with(current)
                        }
                    });
                    if let Some(ValueUndo::Transport(choice)) = old {
                        self.apply_draft_transport(choice, false, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                Some(ValueField::FocusChoice(index)) => {
                    let current = ValueUndo::FocusChoice(self.focus_draft.choices[index]);
                    let old = self.workbench.update(cx, |wb, _| {
                        if redo {
                            wb.take_active_value_redo_with(current)
                        } else {
                            wb.take_active_value_undo_with(current)
                        }
                    });
                    if let Some(ValueUndo::FocusChoice(choice)) = old {
                        self.focus_draft.choices[index] = choice;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                Some(ValueField::FocusShowDialog) => {
                    let current = ValueUndo::Bool(self.focus_draft.show_dialog);
                    let old = self.workbench.update(cx, |wb, _| {
                        if redo {
                            wb.take_active_value_redo_with(current)
                        } else {
                            wb.take_active_value_undo_with(current)
                        }
                    });
                    if let Some(ValueUndo::Bool(v)) = old {
                        self.focus_draft.show_dialog = v;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                _ => {}
            }
        }
        if self.settings_lock_setup {
            match () {
                _ if term_ui::event::is_escape_key(ks) => {
                    self.close_settings_lock_setup(cx);
                    cx.stop_propagation();
                    return;
                }
                _ if term_ui::event::is_enter_key(ks) => {
                    self.save_settings_lock_password(false, cx);
                    cx.stop_propagation();
                    return;
                }
                _ if term_ui::event::is_tab_key(ks) => {
                    self.workbench.update(cx, |wb, wcx| {
                        let next = match wb.active_input {
                            ActiveTextInput::LockCurrent => ActiveTextInput::LockPassword,
                            ActiveTextInput::LockPassword => ActiveTextInput::LockConfirm,
                            _ if wb.lock_state.lock_settings.has_password() => {
                                ActiveTextInput::LockCurrent
                            }
                            _ => ActiveTextInput::LockPassword,
                        };
                        wb.active_input = next;
                        wb.reset_field_selection(next, &*wcx);
                        wb.reset_caret();
                        wcx.notify();
                    });
                    cx.stop_propagation();
                    return;
                }
                _ => {
                    self.workbench
                        .update(cx, |wb, wcx| wb.handle_text_input_key(event, window, wcx));
                    cx.stop_propagation();
                    return;
                }
            }
        }
        if self.modal == ActiveModal::Snippets && self.snippet_add_open {
            match () {
                _ if term_ui::event::is_escape_key(ks) => {
                    self.close_snippet_form(cx);
                    cx.stop_propagation();
                    return;
                }
                _ if term_ui::event::is_enter_key(ks) => {
                    self.submit_snippet_form(cx);
                    cx.stop_propagation();
                    return;
                }
                _ if term_ui::event::is_tab_key(ks) => {
                    self.workbench.update(cx, |wb, wcx| {
                        wb.commit_number_edit(wcx);
                        let next = match wb.active_input {
                            ActiveTextInput::SnippetTitle => ActiveTextInput::SnippetCommand,
                            _ => ActiveTextInput::SnippetTitle,
                        };
                        wb.active_input = next;
                        wb.reset_field_selection(next, &*wcx);
                        wb.reset_caret();
                        wcx.notify();
                    });
                    cx.stop_propagation();
                    return;
                }
                _ => {
                    self.workbench
                        .update(cx, |wb, wcx| wb.handle_text_input_key(event, window, wcx));
                    cx.stop_propagation();
                    return;
                }
            }
        }
        if self.modal == ActiveModal::JumpHost {
            if self.jump_auth_select_open {
                match term_ui::event::select_key(ks) {
                    Some(term_ui::event::SelectKey::Cancel) => {
                        self.jump_auth_select_open = false;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    Some(term_ui::event::SelectKey::Move(m)) => {
                        self.jump_auth_highlight =
                            m.apply(self.jump_auth_highlight, SshAuthPreference::ALL.len());
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    Some(term_ui::event::SelectKey::Confirm) => {
                        let choice = SshAuthPreference::ALL[self.jump_auth_highlight];
                        self.jump_auth_select_open = false;
                        self.workbench.update(cx, |wb, wcx| {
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
                                SshAuthPreference::Auto | SshAuthPreference::PrivateKey
                            ) {
                                wb.draft_state.jump_identity_file.clear();
                            }
                            wcx.notify();
                        });
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    None => {}
                }
            }
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.close_self(window, cx);
                    cx.stop_propagation();
                    return;
                }
                _ if term_ui::event::is_enter_key(ks) => {
                    let result = self.workbench.update(cx, |wb, wcx| {
                        let result = wb.add_jump_host_from_form();
                        wb.status_message = result.as_ref().err().cloned().unwrap_or_default();
                        wcx.notify();
                        result
                    });
                    if result.is_ok() {
                        self.close_self(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => {
                    self.workbench
                        .update(cx, |wb, wcx| wb.handle_text_input_key(event, window, wcx));
                    cx.stop_propagation();
                    return;
                }
            }
        }
        if self.modal == ActiveModal::LogSettings && self.workbench.read(cx).log_level_open {
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel)
                | Some(term_ui::event::SelectKey::Confirm) => {
                    self.workbench.update(cx, |wb, wcx| {
                        wb.log_level_open = false;
                        wcx.notify();
                    });
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    self.workbench.update(cx, |wb, wcx| {
                        let current = LogLevel::ALL
                            .iter()
                            .position(|level| *level == wb.log_draft.level)
                            .unwrap_or(0);
                        wb.log_draft.level = LogLevel::ALL[m.apply(current, LogLevel::ALL.len())];
                        wcx.notify();
                    });
                    cx.stop_propagation();
                    return;
                }
                None => {}
            }
        }
        if self.terminal_colors_select_open {
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.terminal_colors_select_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    self.terminal_colors_highlight =
                        m.apply(self.terminal_colors_highlight, self.terminal_theme_choices.len());
                    self.terminal_theme_scroll
                        .scroll_to_item(self.terminal_colors_highlight);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Confirm) => {
                    self.select_terminal_colors(self.terminal_colors_highlight, cx);
                    cx.stop_propagation();
                    return;
                }
                None => {}
            }
        }
        if self.agent_sound_select_open {
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.agent_sound_select_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    self.agent_sound_highlight = m.apply(
                        self.agent_sound_highlight,
                        crate::shell::agent::AgentSound::SELECTABLE.len(),
                    );
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Confirm) => {
                    let sound =
                        crate::shell::agent::AgentSound::SELECTABLE[self.agent_sound_highlight];
                    self.agent_sound_select_open = false;
                    self.agent_sound_error.clear();
                    self.workbench.update(cx, |wb, wcx| {
                        let old_pair = (
                            wb.preferences_draft.agent_sound_choice,
                            wb.preferences_draft.agent_sound,
                        );
                        if old_pair.0 != sound {
                            wb.record_value_change(
                                ValueField::PrefAgentSoundSelect,
                                ValueUndo::AgentSoundPair(old_pair.0, old_pair.1),
                            );
                        }
                        wb.preferences_draft.agent_sound_choice = sound;
                        if wb.preferences_draft.agent_sound != crate::shell::agent::AgentSound::Off
                        {
                            wb.preferences_draft.agent_sound = sound;
                        }
                        wcx.notify();
                    });
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                None => {}
            }
        }
        if self.tunnel_session_select_open {
            let ssh_tabs: Vec<String> = self
                .workbench
                .read(cx)
                .tabs
                .iter()
                .filter(|tab| tab.profile.transport == TransportKind::Ssh)
                .map(|tab| tab.id.clone())
                .collect();
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.tunnel_session_select_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    if ssh_tabs.is_empty() {
                        self.tunnel_session_select_open = false;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    self.tunnel_session_highlight =
                        m.apply(self.tunnel_session_highlight, ssh_tabs.len());
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Confirm) => {
                    let id = ssh_tabs.get(self.tunnel_session_highlight).cloned();
                    if let Some(id) = id {
                        self.tunnel_session_select_open = false;
                        self.workbench.update(cx, |wb, wcx| {
                            let old = wb.tunnels_panel.read(wcx).draft().session_tab.clone();
                            if old.as_ref() != Some(&id) {
                                wb.record_value_change(
                                    ValueField::TunnelSessionSelect,
                                    ValueUndo::OptText(old),
                                );
                            }
                            wb.tunnels_panel.update(wcx, |panel, pcx| {
                                panel.draft_mut().session_tab = Some(id);
                                pcx.notify();
                            });
                            wcx.notify();
                        });
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }
                None => {}
            }
        }
        if self.auth_method_select_open {
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.auth_method_select_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    self.auth_method_highlight =
                        m.apply(self.auth_method_highlight, SshAuthPreference::ALL.len());
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Confirm) => {
                    let choice = SshAuthPreference::ALL[self.auth_method_highlight];
                    self.auth_method_select_open = false;
                    self.workbench.update(cx, |wb, wcx| {
                        let old = wb.draft_state.draft_ssh_auth;
                        if old != choice {
                            wb.record_value_change(ValueField::NsAuthSelect, ValueUndo::Auth(old));
                        }
                        wb.set_draft_ssh_auth(choice);
                        wcx.notify();
                    });
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                None => {}
            }
        }
        if self.proxy_kind_select_open {
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.proxy_kind_select_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    self.proxy_kind_highlight =
                        m.apply(self.proxy_kind_highlight, ProxyKind::ALL.len());
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Confirm) => {
                    let choice = ProxyKind::ALL[self.proxy_kind_highlight];
                    self.proxy_kind_select_open = false;
                    self.workbench.update(cx, |wb, wcx| {
                        wb.commit_number_edit(wcx);
                        let old = wb.proxy_state.draft_proxy_kind;
                        if old != choice {
                            wb.record_value_change(ValueField::NsProxyKindSelect, ValueUndo::ProxyKind(old));
                        }
                        wb.set_draft_proxy_kind(choice);
                        wcx.notify();
                    });
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                None => {}
            }
        }
        if self.jump_profile_select_open {
            let profiles = self.workbench.read(cx).ssh_explorer_profiles(cx);
            match term_ui::event::select_key(ks) {
                Some(term_ui::event::SelectKey::Cancel) => {
                    self.jump_profile_select_open = false;
                    self.jump_auth_select_open = false;
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Move(m)) => {
                    self.jump_profile_highlight = m.apply(self.jump_profile_highlight, profiles.len());
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                Some(term_ui::event::SelectKey::Confirm) => {
                    // Multi-select: toggling keeps the menu open so several
                    // profiles can be added or removed in one pass.
                    let chosen = profiles.get(self.jump_profile_highlight).cloned();
                    if let Some(profile) = chosen {
                        self.workbench.update(cx, |wb, wcx| {
                            wb.record_value_change(ValueField::NsJumpProfileSelect, ValueUndo::Profile(profile.clone()));
                            let result = wb.toggle_jump_host_from_profile(&profile);
                            wb.status_message = result.err().unwrap_or_default();
                            wcx.notify();
                        });
                    }
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                None => {}
            }
        }
        if self.handle_folder_picker_key(ks, cx) {
            cx.stop_propagation();
            return;
        }
        if term_ui::event::is_escape_key(ks) && self.session_popup.take().is_some() {
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if term_ui::event::is_escape_key(ks) {
            self.close_self(window, cx);
            return;
        }
        if ks.modifiers.control && ks.modifiers.shift && ks.key.eq_ignore_ascii_case("k") {
            self.workbench.update(cx, |wb, wcx| {
                let next = wb.layout.theme_mode.next();
                wb.set_theme_mode(next, wcx);
            });
            return;
        }
        if self.modal == ActiveModal::CommandPalette && term_ui::event::is_enter_key(ks) {
            let (query, commands) = {
                let wb = self.workbench.read(cx);
                (
                    wb.palette_query.to_lowercase(),
                    Self::palette_commands(wb, &*cx),
                )
            };
            if let Some(command) = commands.into_iter().find(|command| {
                !command.disabled
                    && (query.is_empty() || command.keywords.to_lowercase().contains(&query))
            }) {
                self.run_palette_command(command.code, window, cx);
            }
            return;
        }
        if matches!(
            self.workbench.read(cx).active_input,
            ActiveTextInput::NumberField(_)
        ) && term_ui::event::is_enter_key(ks)
        {
            self.workbench
                .update(cx, |wb, wcx| wb.handle_text_input_key(event, window, wcx));
            return;
        }
        if self.modal == ActiveModal::Tunnels && term_ui::event::is_tab_key(ks) {
            let reverse = ks.modifiers.shift;
            self.workbench.update(cx, |wb, wcx| {
                let dynamic = wb.tunnel_draft_is_dynamic(wcx);
                let fields = if dynamic {
                    vec![
                        ActiveTextInput::TunnelName,
                        ActiveTextInput::TunnelBind,
                        ActiveTextInput::TunnelBindPort,
                    ]
                } else {
                    vec![
                        ActiveTextInput::TunnelName,
                        ActiveTextInput::TunnelBind,
                        ActiveTextInput::TunnelBindPort,
                        ActiveTextInput::TunnelTarget,
                        ActiveTextInput::TunnelTargetPort,
                    ]
                };
                let index = fields.iter().position(|field| *field == wb.active_input);
                let next = match (index, reverse) {
                    (Some(i), false) => (i + 1) % fields.len(),
                    (Some(i), true) => (i + fields.len() - 1) % fields.len(),
                    (None, true) => fields.len() - 1,
                    (None, false) => 0,
                };
                wb.active_input = fields[next];
                wb.reset_field_selection(fields[next], &*wcx);
                wb.reset_caret();
                wcx.notify();
            });
            cx.stop_propagation();
            return;
        }
        if self.modal == ActiveModal::NewSession {
            if matches!(
                self.workbench.read(cx).active_input,
                ActiveTextInput::ProxyTestPassword
            ) && term_ui::event::is_enter_key(ks)
            {
                self.test_proxy(cx);
                cx.stop_propagation();
                return;
            }
            if self.session_popup.is_some() && term_ui::event::is_enter_key(ks) {
                cx.stop_propagation();
                return;
            }
            if term_ui::event::is_tab_key(ks) {
                self.workbench.update(cx, |wb, wcx| {
                    wb.commit_number_edit(wcx);
                    wb.active_input = match wb.active_input {
                        ActiveTextInput::NewSessionName => ActiveTextInput::NewSessionHost,
                        ActiveTextInput::NewSessionHost
                            if wb.draft_state.draft_transport == TransportKind::Ssh =>
                        {
                            ActiveTextInput::NewSessionUser
                        }
                        ActiveTextInput::NewSessionHost
                            if matches!(
                                wb.draft_state.draft_transport,
                                TransportKind::Telnet | TransportKind::RawTcp
                            ) =>
                        {
                            ActiveTextInput::NumberField("ns-port")
                        }
                        ActiveTextInput::NewSessionHost
                            if wb.draft_state.draft_transport == TransportKind::Serial =>
                        {
                            ActiveTextInput::NumberField("ns-baud")
                        }
                        ActiveTextInput::NewSessionUser => ActiveTextInput::NumberField("ns-port"),
                        _ => ActiveTextInput::NewSessionName,
                    };
                    if let ActiveTextInput::NumberField(field) = wb.active_input {
                        wb.start_number_edit(field, wcx);
                    }
                    wb.reset_caret();
                    wcx.notify();
                });
                return;
            }
            if term_ui::event::is_enter_key(ks) {
                self.workbench.update(cx, |wb, wcx| {
                    wb.submit_new_session_draft(wcx);
                });
                return;
            }
        }
        self.workbench.update(cx, |wb, wcx| {
            wb.handle_text_input_key(event, window, wcx);
        });
    }
}
