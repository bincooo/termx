use super::*;
use term_ui::NumberField;

/// Limits of a numeric settings field.
struct NumberRange {
    min: f64,
    max: f64,
    /// Arrow key increment, ten times larger with Shift.
    step: f64,
    /// Typed fractions are rounded rather than truncated.
    round: bool,
}

fn number_range(field: &str) -> Option<NumberRange> {
    let (min, max, step, round) = match field {
        "ns-port" | "ns-default-ssh-port" | "ns-proxy-port" | "pref-mcp-port" => {
            (1.0, 65535.0, 1.0, false)
        }
        "ns-baud" => (1.0, 4_000_000.0, 1200.0, false),
        "set-font-size" | "pref-font-size" => (10.0, 24.0, 1.0, true),
        "pref-ui-font-size" => (10.0, 16.0, 1.0, true),
        "pref-scrollback" => (1_000.0, 200_000.0, 1000.0, false),
        "pref-lock-idle" => (0.0, 1440.0, 1.0, false),
        "log-size" => (0.0, 1024.0, 1.0, false),
        "log-keep" => (0.0, 20.0, 1.0, false),
        _ => return None,
    };
    Some(NumberRange {
        min,
        max,
        step,
        round,
    })
}

impl Workbench {
    /// An activity event (focus, click, typing, IME, programmatic rewrite):
    /// show the caret and restart the blink phase.
    pub(in crate::shell) fn reset_caret(&mut self) {
        self.input_caret.reset();
    }

    /// Drop stale input focus after the surface loses focus. Text and
    /// selection data stay intact so refocusing restores them; a pending
    /// number edit is applied without being discarded (its resident
    /// instance keeps text and selection for the next session entry).
    pub(in crate::shell) fn clear_stale_input(&mut self, cx: &mut Context<Self>) -> bool {
        if self.active_input == ActiveTextInput::None {
            return false;
        }
        if let ActiveTextInput::NumberField(field) = self.active_input
            && let Some(draft) = self.number_fields.get(field).cloned()
        {
            self.apply_number_draft(&draft, cx);
        }
        self.active_input = ActiveTextInput::None;
        self.active_value = None;
        true
    }

    /// Clear stale Workbench input focus unless another modal or native
    /// confirmation owns the keyboard. Shared by blur, window-activation and
    /// render fallbacks so their guards cannot drift apart.
    pub(in crate::shell) fn clear_stale_input_when_unowned(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.layout.active_modal.is_some() || self.dialog_state.native_confirmation_open {
            return false;
        }
        self.clear_stale_input(cx)
    }

    /// Whether `field` owns keyboard focus in the window described by `focus`.
    pub(in crate::shell) fn field_focused(
        &self,
        focus: CaretFocus,
        field: ActiveTextInput,
    ) -> bool {
        self.active_input == field && focus.focused
    }

    /// Whether the caret for `field` should be painted: focused field, active
    /// window, collapsed selection and a visible blink phase.
    pub(in crate::shell) fn caret_paintable(
        &self,
        focus: CaretFocus,
        field: ActiveTextInput,
        selection: Option<(usize, usize)>,
    ) -> bool {
        self.input_caret
            .paintable(focus, self.active_input == field, selection)
    }

    pub(in crate::shell) fn number_value_text(&self, field: &str) -> String {
        self.number_value(field)
            .map_or_else(String::new, |value| format!("{value:.0}"))
    }

    fn number_value(&self, field: &str) -> Option<f64> {
        Some(match field {
            "ns-port" => self.draft_state.draft_session_port.into(),
            "ns-default-ssh-port" => self.draft_state.draft_default_ssh_port.into(),
            "ns-baud" => self.draft_state.draft_serial.baud_rate.into(),
            "ns-proxy-port" => self.proxy_state.draft_proxy_port.into(),
            "set-font-size" => self.layout.font_size_px.into(),
            "pref-font-size" => self.preferences_draft.font_size_px.into(),
            "pref-ui-font-size" => self.preferences_draft.ui_font_size.into(),
            "pref-scrollback" => self.preferences_draft.scrollback_lines.into(),
            "pref-mcp-port" => self.preferences_draft.mcp.port.into(),
            "pref-lock-idle" => self.preferences_draft.lock_idle_minutes.into(),
            "log-size" => self.log_draft.max_size_mb.into(),
            "log-keep" => self.log_draft.keep.into(),
            _ => return None,
        })
    }

    /// Stores a value already limited to the field's [`number_range`].
    fn set_number_value(&mut self, field: &str, value: f64, cx: &mut Context<Self>) {
        match field {
            "ns-port" => self.draft_state.draft_session_port = value as u16,
            "ns-default-ssh-port" => self.draft_state.draft_default_ssh_port = value as u16,
            "ns-baud" => self.draft_state.draft_serial.baud_rate = value as u32,
            "ns-proxy-port" => self.proxy_state.draft_proxy_port = value as u16,
            "set-font-size" => {
                self.update_terminal_font_size(value as f32 - self.layout.font_size_px, cx)
            }
            "pref-font-size" => self.preferences_draft.font_size_px = value as f32,
            "pref-ui-font-size" => self.preferences_draft.ui_font_size = value as u32,
            "pref-scrollback" => self.preferences_draft.scrollback_lines = value as u32,
            "pref-mcp-port" => self.preferences_draft.mcp.port = value as u16,
            "pref-lock-idle" => self.preferences_draft.lock_idle_minutes = value as u32,
            "log-size" => self.log_draft.max_size_mb = value as u32,
            "log-keep" => self.log_draft.keep = value as u32,
            _ => {}
        }
    }

    /// Resident instance for the numeric field `field`, created from its
    /// bound value on first use.
    fn number_field_mut(&mut self, field: &'static str) -> &mut NumberField<&'static str> {
        if !self.number_fields.contains_key(field) {
            let text = self.number_value_text(field);
            self.number_fields
                .insert(field, NumberField::new(field, text));
        }
        self.number_fields
            .get_mut(field)
            .expect("number field just inserted")
    }

    /// Render-ready field for `field`: the resident instance's snapshot
    /// while it is being edited, otherwise a fresh instance over the
    /// bound value's text (`bound_text`, formatted by the caller).
    pub(in crate::shell) fn number_snapshot(
        &self,
        field: &'static str,
        bound_text: String,
    ) -> NumberField<&'static str> {
        if self.active_input == ActiveTextInput::NumberField(field)
            && let Some(draft) = self.number_fields.get(field)
        {
            return draft.snapshot();
        }
        NumberField::new(field, bound_text)
    }

    /// Draft text of the resident instance for `field`, if it has begun.
    /// Test-only probe (the settings GUI tests read the scrollback draft
    /// through it); production reads go through `number_snapshot`.
    #[cfg(test)]
    pub(in crate::shell) fn number_field_text(&self, field: &'static str) -> Option<String> {
        self.number_fields.get(field).map(|draft| draft.text().clone())
    }

    pub(in crate::shell) fn start_number_edit(
        &mut self,
        field: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.active_input != ActiveTextInput::NumberField(field) {
            self.commit_number_edit(cx);
            let text = self.number_value_text(field);
            self.number_field_mut(field).set_text(text);
        }
        self.active_input = ActiveTextInput::NumberField(field);
        self.reset_caret();
    }

    /// Commits the currently editing numeric field (if any): its resident
    /// instance's text is parsed into the bound setting. The instance
    /// keeps its text/selection; the next edit session re-begins it from
    /// the bound value via `set_text`.
    pub(in crate::shell) fn commit_number_edit(&mut self, cx: &mut Context<Self>) {
        let ActiveTextInput::NumberField(field) = self.active_input else {
            return;
        };
        let Some(draft) = self.number_fields.get(field).cloned() else {
            return;
        };
        self.apply_number_draft(&draft, cx);
    }

    /// Apply a number draft's text to the bound setting without consuming
    /// the draft, so blur can commit while preserving the draft text and
    /// selection.
    fn apply_number_draft(&mut self, draft: &NumberField<&'static str>, cx: &mut Context<Self>) {
        if let Ok(value) = draft.text().parse::<f64>()
            && value.is_finite()
            && value >= 0.0
            && let Some(range) = number_range(draft.field)
        {
            let value = if range.round {
                value.round()
            } else {
                value.floor()
            };
            self.set_number_value(draft.field, value.clamp(range.min, range.max), cx);
        }
    }

    pub(in crate::shell) fn handle_number_key(
        &mut self,
        field: &'static str,
        key: &gpui::Keystroke,
        pasted: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.start_number_edit(field, cx);
        let action = {
            let Some(draft) = self.number_fields.get_mut(field) else {
                return;
            };
            draft.apply_key(key, pasted.as_deref(), false, &mut *cx)
        };
        match action {
            term_ui::NumberKeyAction::Commit => {
                self.commit_number_edit(cx);
                self.active_input = ActiveTextInput::None;
            }
            term_ui::NumberKeyAction::Step(delta) => {
                self.commit_number_edit(cx);
                // The live terminal size steps by delta, keeping any fraction from the config.
                if field == "set-font-size" {
                    self.update_terminal_font_size(delta as f32, cx);
                } else if let (Some(range), Some(value)) =
                    (number_range(field), self.number_value(field))
                {
                    let value = (value + f64::from(delta) * range.step).clamp(range.min, range.max);
                    self.set_number_value(field, value, cx);
                }
                let text = self.number_value_text(field);
                self.number_field_mut(field).set_text(text);
            }
            term_ui::NumberKeyAction::Edited => {}
        }
        cx.notify();
    }

    /// Marks `field` as the focused value control (the Ctrl+Z target)
    /// without recording a change (e.g. a select trigger opening).
    pub(in crate::shell) fn focus_value(&mut self, field: ValueField) {
        self.active_value = Some(field);
    }

    /// Records `previous` as the undo step for `field` and marks it
    /// focused. Value-control change handlers call this with the value
    /// they are about to replace.
    pub(in crate::shell) fn record_value_change(&mut self, field: ValueField, previous: ValueUndo) {
        self.active_value = Some(field);
        self.value_histories
            .entry(field)
            .or_default()
            .record(previous);
    }

    /// Pops the active value field's undo step without applying it, for
    /// dialog-owned fields the dialog window applies itself (transport,
    /// focus choices): `current` (the value about to be replaced) is
    /// pushed onto the redo stack. Returns `None` when nothing is
    /// active/recorded.
    pub(in crate::shell) fn take_active_value_undo_with(
        &mut self,
        current: ValueUndo,
    ) -> Option<ValueUndo> {
        let field = self.active_value?;
        let history = self.value_histories.get(&field)?;
        let restored = history.undo()?;
        history.push_future(current);
        Some(restored)
    }

    /// Redo counterpart of [`take_active_value_undo_with`](Workbench::take_active_value_undo_with).
    pub(in crate::shell) fn take_active_value_redo_with(
        &mut self,
        current: ValueUndo,
    ) -> Option<ValueUndo> {
        let field = self.active_value?;
        let history = self.value_histories.get(&field)?;
        let restored = history.redo()?;
        history.push_past(current);
        Some(restored)
    }

    /// Snapshot of `field`'s current value, for redo bookkeeping: undo
    /// pushes it onto the redo stack (and redo onto the undo stack)
    /// before the restored value is written back. Returns `None` for
    /// fields with no Workbench-side snapshot — the jump-profile toggle
    /// (re-toggling the popped profile is its own inverse, so callers
    /// substitute the popped value) and the dialog-owned focus fields
    /// (the dialog window snapshots its own draft).
    fn current_value_undo(&self, field: ValueField, cx: &App) -> Option<ValueUndo> {
        Some(match field {
            ValueField::PrefOpacity => ValueUndo::U8(self.preferences_draft.window_opacity),
            ValueField::PrefLigatures => ValueUndo::Bool(self.preferences_draft.ligatures),
            ValueField::PrefCursorBlink => ValueUndo::Bool(self.preferences_draft.cursor_blink),
            ValueField::PrefAgentSoundSwitch => {
                ValueUndo::AgentSound(self.preferences_draft.agent_sound)
            }
            ValueField::PrefAgentSoundSelect => ValueUndo::AgentSoundPair(
                self.preferences_draft.agent_sound_choice,
                self.preferences_draft.agent_sound,
            ),
            ValueField::PrefTerminalScheme => {
                ValueUndo::Text(self.preferences_draft.terminal_scheme_path.clone())
            }
            ValueField::PrefTerminalFont => {
                ValueUndo::OptText(self.preferences_draft.terminal_font.clone())
            }
            ValueField::PrefUiFont => ValueUndo::OptText(self.preferences_draft.ui_font.clone()),
            ValueField::PrefLanguage => ValueUndo::Language(self.preferences_draft.language),
            ValueField::PrefTheme => ValueUndo::Theme(self.preferences_draft.theme),
            ValueField::PrefBold => ValueUndo::Bool(self.preferences_draft.bold_text),
            ValueField::PrefTitlebar => ValueUndo::Bool(self.preferences_draft.native_titlebar),
            ValueField::PrefCursorStyle => ValueUndo::U8(self.preferences_draft.cursor_style),
            ValueField::PrefLockPrompt => {
                ValueUndo::Bool(self.preferences_draft.lock_skip_prompt)
            }
            ValueField::PrefMcpEnabled => ValueUndo::Bool(self.preferences_draft.mcp.enabled),
            ValueField::PrefMcpAllowWrite => {
                ValueUndo::Bool(self.preferences_draft.mcp.allow_write)
            }
            ValueField::LogLevelSelect => ValueUndo::LogLevel(self.log_draft.level),
            ValueField::LogFormatSeg => ValueUndo::LogFormat(self.log_draft.format),
            ValueField::NsHostSelect | ValueField::NsSerialDeviceSeg => {
                ValueUndo::Text(self.draft_state.draft_session_host.text().clone())
            }
            ValueField::NsTermSelect => {
                ValueUndo::Text(self.draft_state.draft_session_term.text().clone())
            }
            ValueField::NsJumpAuthSelect => ValueUndo::Auth(self.draft_state.jump_auth),
            ValueField::NsAuthSelect => ValueUndo::Auth(self.draft_state.draft_ssh_auth),
            ValueField::NsProxyKindSelect
            | ValueField::NsProxyKindSeg
            | ValueField::GlobalProxyKindSeg => {
                ValueUndo::ProxyKind(self.proxy_state.draft_proxy_kind)
            }
            ValueField::NsTransportSeg => ValueUndo::Transport(self.draft_state.draft_transport),
            ValueField::NsSerialDataBits => {
                ValueUndo::SerialBits(self.draft_state.draft_serial.data_bits)
            }
            ValueField::NsSerialParity => {
                ValueUndo::SerialParity(self.draft_state.draft_serial.parity)
            }
            ValueField::NsSerialStopBits => {
                ValueUndo::SerialStop(self.draft_state.draft_serial.stop_bits)
            }
            ValueField::NsSerialFlow => {
                ValueUndo::SerialFlow(self.draft_state.draft_serial.flow_control)
            }
            ValueField::NsRememberProxyPassword => {
                ValueUndo::Bool(self.draft_session_proxy_remember)
            }
            ValueField::NsLocalEcho => ValueUndo::Bool(self.draft_state.draft_local_echo),
            ValueField::NsSftpEnabled => ValueUndo::Bool(self.draft_state.draft_sftp_enabled),
            ValueField::NsJumpProfileSelect => return None,
            ValueField::NsFolderSelect => {
                ValueUndo::OptText(self.draft_state.draft_parent_folder.clone())
            }
            ValueField::GlobalProxyRemember => {
                ValueUndo::Bool(self.proxy_state.draft_proxy_remember_password)
            }
            ValueField::LockSkipPrompt => ValueUndo::Bool(self.lock_state.lock_skip_prompt),
            ValueField::SshRemember => ValueUndo::Bool(self.ssh_remember_password),
            ValueField::FocusChoice(_) | ValueField::FocusShowDialog => return None,
            ValueField::TunnelKindSeg => {
                ValueUndo::TunnelKind(self.tunnels_panel.read(cx).draft().kind)
            }
            ValueField::TunnelAutoStart => {
                ValueUndo::Bool(self.tunnels_panel.read(cx).draft().auto_start)
            }
            ValueField::TunnelSessionSelect => {
                ValueUndo::OptText(self.tunnels_panel.read(cx).draft().session_tab.clone())
            }
        })
    }

    /// Ctrl+Z for value controls: pops the focused field's last recorded
    /// previous value, remembers the current value for redo, and writes
    /// the restored value back. Returns whether a step ran.
    pub(in crate::shell) fn undo_active_value(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(field) = self.active_value else {
            return false;
        };
        let stepped = {
            let Some(history) = self.value_histories.get(&field) else {
                return false;
            };
            let Some(restored) = history.undo() else {
                return false;
            };
            let current = self
                .current_value_undo(field, &*cx)
                .unwrap_or_else(|| restored.clone());
            history.push_future(current);
            restored
        };
        self.apply_value_undo(field, stepped, cx);
        cx.notify();
        true
    }

    /// Ctrl+Shift+Z counterpart of
    /// [`undo_active_value`](Workbench::undo_active_value).
    pub(in crate::shell) fn redo_active_value(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(field) = self.active_value else {
            return false;
        };
        let stepped = {
            let Some(history) = self.value_histories.get(&field) else {
                return false;
            };
            let Some(restored) = history.redo() else {
                return false;
            };
            let current = self
                .current_value_undo(field, &*cx)
                .unwrap_or_else(|| restored.clone());
            history.push_past(current);
            restored
        };
        self.apply_value_undo(field, stepped, cx);
        cx.notify();
        true
    }

    /// Writes a recorded previous value back to its field. Dialog-owned
    /// fields (transport segmented, focus choices/show-dialog) never
    /// reach here: the dialog window intercepts Ctrl+Z/Ctrl+Shift+Z for them and
    /// applies through its own state (see `take_active_value_undo_with`).
    fn apply_value_undo(&mut self, field: ValueField, value: ValueUndo, cx: &mut Context<Self>) {
        match field {
            ValueField::PrefOpacity => {
                if let ValueUndo::U8(v) = value {
                    self.preferences_draft.window_opacity = v;
                }
            }
            ValueField::PrefLigatures => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.ligatures = v;
                }
            }
            ValueField::PrefCursorBlink => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.cursor_blink = v;
                }
            }
            ValueField::PrefAgentSoundSwitch => {
                if let ValueUndo::AgentSound(v) = value {
                    self.preferences_draft.agent_sound = v;
                }
            }
            ValueField::PrefAgentSoundSelect => {
                if let ValueUndo::AgentSoundPair(choice, current) = value {
                    self.preferences_draft.agent_sound_choice = choice;
                    self.preferences_draft.agent_sound = current;
                }
            }
            ValueField::PrefTerminalScheme => {
                if let ValueUndo::Text(v) = value {
                    self.preferences_draft.terminal_scheme_path = v;
                }
            }
            ValueField::PrefTerminalFont => {
                if let ValueUndo::OptText(v) = value {
                    self.preferences_draft.terminal_font = v;
                }
            }
            ValueField::PrefUiFont => {
                if let ValueUndo::OptText(v) = value {
                    self.preferences_draft.ui_font = v;
                }
            }
            ValueField::PrefLanguage => {
                if let ValueUndo::Language(v) = value {
                    self.preferences_draft.language = v;
                }
            }
            ValueField::PrefTheme => {
                if let ValueUndo::Theme(v) = value {
                    self.preferences_draft.theme = v;
                }
            }
            ValueField::PrefBold => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.bold_text = v;
                }
            }
            ValueField::PrefTitlebar => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.native_titlebar = v;
                }
            }
            ValueField::PrefCursorStyle => {
                if let ValueUndo::U8(v) = value {
                    self.preferences_draft.cursor_style = v;
                }
            }
            ValueField::PrefLockPrompt => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.lock_skip_prompt = v;
                }
            }
            ValueField::PrefMcpEnabled => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.mcp.enabled = v;
                }
            }
            ValueField::PrefMcpAllowWrite => {
                if let ValueUndo::Bool(v) = value {
                    self.preferences_draft.mcp.allow_write = v;
                }
            }
            ValueField::LogLevelSelect => {
                if let ValueUndo::LogLevel(v) = value {
                    self.log_draft.level = v;
                }
            }
            ValueField::LogFormatSeg => {
                if let ValueUndo::LogFormat(v) = value {
                    self.log_draft.format = v;
                }
            }
            ValueField::NsHostSelect => {
                if let ValueUndo::Text(v) = value {
                    self.draft_state.draft_session_host.set_text(v);
                }
            }
            ValueField::NsTermSelect => {
                if let ValueUndo::Text(v) = value {
                    self.draft_state.draft_session_term.set_text(v);
                }
            }
            ValueField::NsJumpAuthSelect => {
                if let ValueUndo::Auth(v) = value {
                    self.draft_state.jump_auth = v;
                    if v != SshAuthPreference::Password {
                        self.draft_state.jump_password.zeroize();
                        self.draft_state.jump_remember_password = false;
                    }
                    if !matches!(v, SshAuthPreference::Auto | SshAuthPreference::PrivateKey) {
                        self.draft_state.jump_identity_file.clear();
                    }
                }
            }
            ValueField::NsAuthSelect => {
                if let ValueUndo::Auth(v) = value {
                    self.set_draft_ssh_auth(v);
                }
            }
            ValueField::NsProxyKindSelect | ValueField::NsProxyKindSeg => {
                if let ValueUndo::ProxyKind(v) = value {
                    self.set_draft_proxy_kind(v);
                }
            }
            ValueField::NsTransportSeg => {
                // Applied by the dialog window (host-swap state lives there).
            }
            ValueField::NsSerialDeviceSeg => {
                if let ValueUndo::Text(v) = value {
                    self.draft_state.draft_session_host.set_text(v);
                }
            }
            ValueField::NsSerialDataBits => {
                if let ValueUndo::SerialBits(v) = value {
                    self.draft_state.draft_serial.data_bits = v;
                }
            }
            ValueField::NsSerialParity => {
                if let ValueUndo::SerialParity(v) = value {
                    self.draft_state.draft_serial.parity = v;
                }
            }
            ValueField::NsSerialStopBits => {
                if let ValueUndo::SerialStop(v) = value {
                    self.draft_state.draft_serial.stop_bits = v;
                }
            }
            ValueField::NsSerialFlow => {
                if let ValueUndo::SerialFlow(v) = value {
                    self.draft_state.draft_serial.flow_control = v;
                }
            }
            ValueField::NsRememberProxyPassword => {
                if let ValueUndo::Bool(v) = value {
                    self.draft_session_proxy_remember = v;
                }
            }
            ValueField::NsLocalEcho => {
                if let ValueUndo::Bool(v) = value {
                    self.draft_state.draft_local_echo = v;
                }
            }
            ValueField::NsSftpEnabled => {
                if let ValueUndo::Bool(v) = value {
                    self.draft_state.draft_sftp_enabled = v;
                }
            }
            ValueField::NsJumpProfileSelect => {
                if let ValueUndo::Profile(p) = value {
                    self.status_message =
                        self.toggle_jump_host_from_profile(&p).err().unwrap_or_default();
                }
            }
            ValueField::NsFolderSelect => {
                if let ValueUndo::OptText(v) = value {
                    self.draft_state.draft_parent_folder = v;
                }
            }
            ValueField::GlobalProxyKindSeg => {
                if let ValueUndo::ProxyKind(v) = value {
                    if self.proxy_state.draft_proxy_kind != v {
                        self.proxy_state.draft_proxy_port =
                            if v == ProxyKind::HttpConnect { 8080 } else { 1080 };
                    }
                    self.proxy_state.draft_proxy_kind = v;
                    self.active_input = ActiveTextInput::None;
                    self.status_message.clear();
                }
            }
            ValueField::GlobalProxyRemember => {
                if let ValueUndo::Bool(v) = value {
                    self.proxy_state.draft_proxy_remember_password = v;
                }
            }
            ValueField::LockSkipPrompt => {
                if let ValueUndo::Bool(v) = value {
                    self.lock_state.lock_skip_prompt = v;
                }
            }
            ValueField::SshRemember => {
                if let ValueUndo::Bool(v) = value {
                    self.ssh_remember_password = v;
                }
            }
            ValueField::FocusChoice(_) | ValueField::FocusShowDialog => {
                // Applied by the dialog window (focus draft lives there).
            }
            ValueField::TunnelKindSeg => {
                if let ValueUndo::TunnelKind(kind) = value {
                    self.tunnels_panel.update(cx, |panel, pcx| {
                        panel.draft_mut().kind = kind;
                        pcx.notify();
                    });
                    if kind == term_tunnel::Kind::Dynamic
                        && matches!(
                            self.active_input,
                            ActiveTextInput::TunnelTarget | ActiveTextInput::TunnelTargetPort
                        )
                    {
                        self.active_input = ActiveTextInput::TunnelBind;
                        self.reset_caret();
                    }
                }
            }
            ValueField::TunnelAutoStart => {
                if let ValueUndo::Bool(v) = value {
                    self.tunnels_panel.update(cx, |panel, pcx| {
                        panel.draft_mut().auto_start = v;
                        pcx.notify();
                    });
                }
            }
            ValueField::TunnelSessionSelect => {
                if let ValueUndo::OptText(v) = value {
                    self.tunnels_panel.update(cx, |panel, pcx| {
                        panel.draft_mut().session_tab = v;
                        pcx.notify();
                    });
                }
            }
        }
    }

    /// Runs `f` over the resident [`term_ui::TextField`] backing `field`:
    /// ordinary draft fields return their own instance; fields whose text
    /// stays in host storage (credentials, font names, log path, tunnel
    /// draft) return their selection instance from `external_text_fields`.
    pub(in crate::shell) fn with_text_field<R>(
        &self,
        field: ActiveTextInput,
        f: impl FnOnce(&term_ui::TextField<'static>) -> R,
    ) -> Option<R> {
        match field {
            ActiveTextInput::PaletteSearch => Some(f(&self.palette_query)),
            ActiveTextInput::NewSessionName => Some(f(&self.draft_state.draft_session_name)),
            ActiveTextInput::SnippetTitle => Some(f(&self.snippet_draft_title)),
            ActiveTextInput::SnippetCommand => Some(f(&self.snippet_draft_command)),
            ActiveTextInput::NewSessionHost => Some(f(&self.draft_state.draft_session_host)),
            ActiveTextInput::NewSessionTerm => Some(f(&self.draft_state.draft_session_term)),
            ActiveTextInput::NewSessionUser => Some(f(&self.draft_state.draft_session_user)),
            ActiveTextInput::NewSessionIdentityFile => {
                Some(f(&self.draft_state.draft_identity_file))
            }
            ActiveTextInput::NewSessionDefaultShell => {
                Some(f(&self.draft_state.draft_default_shell))
            }
            ActiveTextInput::NewSessionProxyHost => Some(f(&self.proxy_state.draft_proxy_host)),
            ActiveTextInput::NewSessionProxyUser => {
                Some(f(&self.proxy_state.draft_proxy_username))
            }
            ActiveTextInput::JumpHostHost => Some(f(&self.draft_state.jump_host)),
            ActiveTextInput::JumpHostUser => Some(f(&self.draft_state.jump_user)),
            ActiveTextInput::JumpHostPort => Some(f(&self.draft_state.jump_port)),
            ActiveTextInput::JumpHostIdentityFile => {
                Some(f(&self.draft_state.jump_identity_file))
            }
            ActiveTextInput::GlobalProxyTestTarget => {
                Some(f(&self.proxy_state.global_proxy_test_target))
            }
            ActiveTextInput::WindowName => Some(f(&self.window_name_draft)),
            ActiveTextInput::LockPassword => Some(f(&self.lock_state.lock_password)),
            ActiveTextInput::LockConfirm => Some(f(&self.lock_state.lock_confirm)),
            ActiveTextInput::LockCurrent => Some(f(&self.lock_state.lock_current)),
            ActiveTextInput::NewSessionPassword
            | ActiveTextInput::JumpHostPassword
            | ActiveTextInput::ProxyTestPassword
            | ActiveTextInput::SshPassword
            | ActiveTextInput::TerminalFont
            | ActiveTextInput::UiFont
            | ActiveTextInput::LogPath
            | ActiveTextInput::TunnelName
            | ActiveTextInput::TunnelBind
            | ActiveTextInput::TunnelBindPort
            | ActiveTextInput::TunnelTarget
            | ActiveTextInput::TunnelTargetPort => self
                .external_text_fields
                .borrow()
                .get(&field)
                .map(|inst| f(inst)),
            _ => None,
        }
    }

    /// Mutable variant of [`with_text_field`](Workbench::with_text_field);
    /// external-text fields get their selection instance created on demand.
    pub(in crate::shell) fn with_text_field_mut<R>(
        &mut self,
        field: ActiveTextInput,
        f: impl FnOnce(&mut term_ui::TextField<'static>) -> R,
    ) -> Option<R> {
        match field {
            ActiveTextInput::PaletteSearch => Some(f(&mut self.palette_query)),
            ActiveTextInput::NewSessionName => Some(f(&mut self.draft_state.draft_session_name)),
            ActiveTextInput::SnippetTitle => Some(f(&mut self.snippet_draft_title)),
            ActiveTextInput::SnippetCommand => Some(f(&mut self.snippet_draft_command)),
            ActiveTextInput::NewSessionHost => Some(f(&mut self.draft_state.draft_session_host)),
            ActiveTextInput::NewSessionTerm => Some(f(&mut self.draft_state.draft_session_term)),
            ActiveTextInput::NewSessionUser => Some(f(&mut self.draft_state.draft_session_user)),
            ActiveTextInput::NewSessionIdentityFile => {
                Some(f(&mut self.draft_state.draft_identity_file))
            }
            ActiveTextInput::NewSessionDefaultShell => {
                Some(f(&mut self.draft_state.draft_default_shell))
            }
            ActiveTextInput::NewSessionProxyHost => {
                Some(f(&mut self.proxy_state.draft_proxy_host))
            }
            ActiveTextInput::NewSessionProxyUser => {
                Some(f(&mut self.proxy_state.draft_proxy_username))
            }
            ActiveTextInput::JumpHostHost => Some(f(&mut self.draft_state.jump_host)),
            ActiveTextInput::JumpHostUser => Some(f(&mut self.draft_state.jump_user)),
            ActiveTextInput::JumpHostPort => Some(f(&mut self.draft_state.jump_port)),
            ActiveTextInput::JumpHostIdentityFile => {
                Some(f(&mut self.draft_state.jump_identity_file))
            }
            ActiveTextInput::GlobalProxyTestTarget => {
                Some(f(&mut self.proxy_state.global_proxy_test_target))
            }
            ActiveTextInput::WindowName => Some(f(&mut self.window_name_draft)),
            ActiveTextInput::LockPassword => Some(f(&mut self.lock_state.lock_password)),
            ActiveTextInput::LockConfirm => Some(f(&mut self.lock_state.lock_confirm)),
            ActiveTextInput::LockCurrent => Some(f(&mut self.lock_state.lock_current)),
            ActiveTextInput::NewSessionPassword
            | ActiveTextInput::JumpHostPassword
            | ActiveTextInput::ProxyTestPassword
            | ActiveTextInput::SshPassword
            | ActiveTextInput::TerminalFont
            | ActiveTextInput::UiFont
            | ActiveTextInput::LogPath
            | ActiveTextInput::TunnelName
            | ActiveTextInput::TunnelBind
            | ActiveTextInput::TunnelBindPort
            | ActiveTextInput::TunnelTarget
            | ActiveTextInput::TunnelTargetPort => Some(
                f(self
                    .external_text_fields
                    .get_mut()
                    .entry(field)
                    .or_default()),
            ),
            _ => None,
        }
    }

    /// Editing engine over `text` (a working clone of the field value)
    /// with `field`'s own selection state, for key handling that writes
    /// the result back through `ime_set_text`.
    pub(in crate::shell) fn field_engine<'a>(
        &'a mut self,
        field: ActiveTextInput,
        text: &'a mut String,
    ) -> Option<term_ui::TextField<'a>> {
        match field {
            ActiveTextInput::PaletteSearch => Some(self.palette_query.engine_with_text(text)),
            ActiveTextInput::NewSessionName => {
                Some(self.draft_state.draft_session_name.engine_with_text(text))
            }
            ActiveTextInput::SnippetTitle => {
                Some(self.snippet_draft_title.engine_with_text(text))
            }
            ActiveTextInput::SnippetCommand => {
                Some(self.snippet_draft_command.engine_with_text(text))
            }
            ActiveTextInput::NewSessionHost => {
                Some(self.draft_state.draft_session_host.engine_with_text(text))
            }
            ActiveTextInput::NewSessionTerm => {
                Some(self.draft_state.draft_session_term.engine_with_text(text))
            }
            ActiveTextInput::NewSessionUser => {
                Some(self.draft_state.draft_session_user.engine_with_text(text))
            }
            ActiveTextInput::NewSessionIdentityFile => {
                Some(self.draft_state.draft_identity_file.engine_with_text(text))
            }
            ActiveTextInput::NewSessionDefaultShell => {
                Some(self.draft_state.draft_default_shell.engine_with_text(text))
            }
            ActiveTextInput::NewSessionProxyHost => {
                Some(self.proxy_state.draft_proxy_host.engine_with_text(text))
            }
            ActiveTextInput::NewSessionProxyUser => {
                Some(self.proxy_state.draft_proxy_username.engine_with_text(text))
            }
            ActiveTextInput::JumpHostHost => {
                Some(self.draft_state.jump_host.engine_with_text(text))
            }
            ActiveTextInput::JumpHostUser => Some(self.draft_state.jump_user.engine_with_text(text)),
            ActiveTextInput::JumpHostPort => Some(self.draft_state.jump_port.engine_with_text(text)),
            ActiveTextInput::JumpHostIdentityFile => {
                Some(self.draft_state.jump_identity_file.engine_with_text(text))
            }
            ActiveTextInput::GlobalProxyTestTarget => {
                Some(self.proxy_state.global_proxy_test_target.engine_with_text(text))
            }
            ActiveTextInput::WindowName => Some(self.window_name_draft.engine_with_text(text)),
            ActiveTextInput::LockPassword => {
                Some(self.lock_state.lock_password.engine_with_text(text))
            }
            ActiveTextInput::LockConfirm => Some(self.lock_state.lock_confirm.engine_with_text(text)),
            ActiveTextInput::LockCurrent => Some(self.lock_state.lock_current.engine_with_text(text)),
            ActiveTextInput::NewSessionPassword
            | ActiveTextInput::JumpHostPassword
            | ActiveTextInput::ProxyTestPassword
            | ActiveTextInput::SshPassword
            | ActiveTextInput::TerminalFont
            | ActiveTextInput::UiFont
            | ActiveTextInput::LogPath
            | ActiveTextInput::TunnelName
            | ActiveTextInput::TunnelBind
            | ActiveTextInput::TunnelBindPort
            | ActiveTextInput::TunnelTarget
            | ActiveTextInput::TunnelTargetPort => Some(
                self.external_text_fields
                    .get_mut()
                    .entry(field)
                    .or_default()
                    .engine_with_text(text),
            ),
            _ => None,
        }
    }

    pub(in crate::shell) fn field_marked(
        &self,
        field: ActiveTextInput,
    ) -> Option<std::ops::Range<usize>> {
        self.with_text_field(field, |inst| inst.marked().clone())
            .flatten()
    }

    pub(in crate::shell) fn clear_field_marked(&mut self, field: ActiveTextInput) {
        let _ = self.with_text_field_mut(field, |inst| inst.clear_marked());
    }

    pub(in crate::shell) fn set_field_anchor(&mut self, field: ActiveTextInput, anchor: usize) {
        let _ = self.with_text_field_mut(field, |inst| inst.set_anchor(anchor));
    }

    pub(in crate::shell) fn set_field_cursor(&mut self, field: ActiveTextInput, cursor: usize) {
        let _ = self.with_text_field_mut(field, |inst| inst.set_cursor(cursor));
    }

    pub(in crate::shell) fn set_field_selection(
        &mut self,
        field: ActiveTextInput,
        anchor: usize,
        cursor: usize,
    ) {
        let _ = self.with_text_field_mut(field, |inst| inst.set_selection(anchor, cursor));
    }

    /// Collapses `field`'s selection to the end of its current text and
    /// drops any IME marked range (the focus-activation placement).
    pub(in crate::shell) fn reset_field_selection(&mut self, field: ActiveTextInput, cx: &App) {
        let len = self.ime_text_for(field, cx).map_or(0, |text| text.len());
        let _ = self.with_text_field_mut(field, |inst| {
            inst.set_selection(len, len);
            inst.clear_marked();
        });
    }

    pub(in crate::shell) fn edit_selection(
        &self,
        field: ActiveTextInput,
        text: &str,
    ) -> (usize, usize) {
        self.with_text_field(field, |inst| inst.selection_for(text))
            .unwrap_or_else(|| (text.len(), text.len()))
    }

    /// Shared scroll viewport for a numeric field's draft (keyed by its
    /// `ActiveTextInput::NumberField(id)`), mirroring the viewport
    /// `text_field` keeps for text fields.
    pub(in crate::shell) fn number_viewport(
        &self,
        field: ActiveTextInput,
    ) -> term_ui::TextViewport {
        self.text_viewports
            .borrow_mut()
            .entry(field)
            .or_default()
            .clone()
    }

    /// Standard single-line text field over workbench edit state: live
    /// text painting (placeholder/caret/selection) plus scrolling-hitbox
    /// selection handling, as a `term_ui::TextField` owned snapshot ready
    /// to drop into any field shell.
    pub(in crate::shell) fn text_field(
        &self,
        focus: CaretFocus,
        field: ActiveTextInput,
        text: String,
        display: String,
        start: usize,
        entity: Entity<Self>,
        focus_handle: FocusHandle,
    ) -> term_ui::TextField<'static> {
        let ui = &self.theme.ui;
        let field_focused = self.field_focused(focus, field);
        let (anchor, cursor) = self.edit_selection(field, &text);
        let lo = anchor.min(cursor);
        let hi = anchor.max(cursor);
        let selection = (lo != hi).then_some((lo, hi));
        let drag_entity = entity.clone();
        let up_entity = entity.clone();
        let is_number = matches!(field, ActiveTextInput::NumberField(_));
        let id = SharedString::from(format!("input-selection-{field:?}-{start}"));
        let viewport = self
            .text_viewports
            .borrow_mut()
            .entry(field)
            .or_default()
            .clone();
        let hitbox_cursor = if self.active_input != field {
            None
        } else if let ActiveTextInput::NumberField(id) = field {
            self.number_fields.get(id).map(|draft| draft.cursor())
        } else {
            Some(
                self.edit_selection(field, &text)
                    .1
                    .saturating_sub(start)
                    .min(text.len()),
            )
        };
        term_ui::TextField::owned(text, anchor, cursor, self.field_marked(field))
            .id(id)
            .display(display)
            .focused(field_focused && focus.window_active)
            .paint_selection(term_ui::visible_selection(field_focused, focus.window_active, selection))
            .caret_visible(self.caret_paintable(focus, field, selection))
            .colors(term_ui::EditableTextColors::from_ui(ui))
            .align_right(is_number)
            .viewport(viewport)
            .hitbox_cursor(hitbox_cursor)
            .on_down(move |pos, ev, window, cx| {
                window.focus(&focus_handle, cx);
                entity.update(cx, |this, cx| {
                    let previous = this.active_input == field;
                    if let ActiveTextInput::NumberField(id) = field {
                        this.start_number_edit(id, cx);
                        let draft = this.number_field_mut(id);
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
                    } else {
                        this.commit_number_edit(cx);
                        this.active_input = field;
                        let cursor = start + pos;
                        if !ev.modifiers.shift || !previous {
                            this.set_field_anchor(field, cursor);
                        }
                        this.set_field_cursor(field, cursor);
                        if ev.click_count >= 2 {
                            let len = this.ime_text(&*cx).map_or(0, |text| text.len());
                            this.set_field_selection(field, 0, len);
                        }
                    }
                    this.clear_field_marked(field);
                    this.edit_dragging = ev.click_count < 2;
                    this.reset_caret();
                    cx.notify();
                });
            })
            .on_drag(move |pos, cx| {
                drag_entity.update(cx, |this, cx| {
                    if this.edit_dragging && this.active_input == field {
                        if let ActiveTextInput::NumberField(id) = field {
                            if let Some(draft) = this.number_fields.get_mut(id) {
                                draft.set_cursor(pos.min(draft.text().len()));
                            }
                        } else {
                            this.set_field_cursor(field, start + pos);
                        }
                        this.reset_caret();
                        cx.notify();
                    }
                });
            })
            .on_up(move |cx| {
                up_entity.update(cx, |this, _| this.edit_dragging = false);
            }
        )
    }

    /// Password hit testing uses only bullet positions and byte offsets, never the secret itself.
    pub(in crate::shell) fn masked_text_field(
        &self,
        focus: CaretFocus,
        field: ActiveTextInput,
        value: &str,
        placeholder: &str,
        entity: Entity<Self>,
        focus_handle: FocusHandle,
    ) -> term_ui::TextField<'static> {
        let ui = &self.theme.ui;
        let field_focused = self.field_focused(focus, field);
        let mask = masked_text(value);
        let (anchor, cursor) = self.edit_selection(field, value);
        let raw_selection = term_ui::selection_range(anchor, cursor);
        let masked_selection = raw_selection
            .map(|(lo, hi)| (masked_offset(value, lo), masked_offset(value, hi)));
        let masked_cursor = masked_offset(value, cursor);
        let mut offsets: Vec<usize> = value.char_indices().map(|(i, _)| i).collect();
        offsets.push(value.len());
        let offsets = Rc::new(offsets);
        let drag_offsets = offsets.clone();
        let drag_entity = entity.clone();
        let up_entity = entity.clone();
        let viewport = self
            .text_viewports
            .borrow_mut()
            .entry(field)
            .or_default()
            .clone();
        let hitbox_cursor = (self.active_input == field).then_some(masked_cursor);
        term_ui::TextField::owned(
            mask.clone(),
            masked_offset(value, anchor),
            masked_cursor,
            self.field_marked(field),
        )
        .id(SharedString::from(format!("masked-input-{field:?}")))
        .display(if mask.is_empty() && !field_focused {
            placeholder.to_string()
        } else {
            mask
        })
        .focused(field_focused && focus.window_active)
        .paint_selection(term_ui::visible_selection(
            field_focused,
            focus.window_active,
            masked_selection,
        ))
        .caret_visible(self.caret_paintable(focus, field, raw_selection))
        .colors(term_ui::EditableTextColors::from_ui(ui))
        .viewport(viewport)
        .hitbox_cursor(hitbox_cursor)
            .on_down(move |pos, ev, window, cx| {
                window.focus(&focus_handle, cx);
                let byte = offsets[(pos / PASSWORD_MASK.len_utf8()).min(offsets.len() - 1)];
                entity.update(cx, |this, cx| {
                    let previous = this.active_input == field;
                    this.commit_number_edit(cx);
                    this.active_input = field;
                    if !ev.modifiers.shift || !previous {
                        this.set_field_anchor(field, byte);
                    }
                    this.set_field_cursor(field, byte);
                    if ev.click_count >= 2 {
                        let len = this.ime_text(&*cx).map_or(0, |text| text.len());
                        this.set_field_selection(field, 0, len);
                    }
                    this.clear_field_marked(field);
                    this.edit_dragging = ev.click_count < 2;
                    this.reset_caret();
                    cx.notify();
                });
            })
            .on_drag(move |pos, cx| {
                let byte =
                    drag_offsets[(pos / PASSWORD_MASK.len_utf8()).min(drag_offsets.len() - 1)];
                drag_entity.update(cx, |this, cx| {
                    if this.edit_dragging && this.active_input == field {
                        this.set_field_cursor(field, byte);
                        this.reset_caret();
                        cx.notify();
                    }
                });
            })
            .on_up(move |cx| {
                up_entity.update(cx, |this, _| this.edit_dragging = false);
            }
        )
    }

    /// Handles selection and editing in the native single- and multi-line fields.
    pub(in crate::shell) fn edit_field_key(
        &mut self,
        ks: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) {
        let field = self.active_input;
        let Some(current) = self.ime_text(&*cx) else {
            return;
        };
        let mut text = Zeroizing::new(current);
        let cmd = ks.modifiers.control || ks.modifiers.platform;
        let shift = ks.modifiers.shift;
        // Text undo/redo: the engine view shares the resident field's
        // history and restores into the working clone, which the usual
        // write-back below publishes. Consumed even with nothing to
        // undo, so the chord never falls through to the terminal.
        if term_ui::event::is_undo_key(ks) || term_ui::event::is_redo_key(ks) {
            if let Some(mut engine) = self.field_engine(field, &mut text) {
                if term_ui::event::is_redo_key(ks) {
                    engine.redo();
                } else {
                    engine.undo();
                }
            }
            self.ime_set_text(cx, std::mem::take(&mut *text));
            self.reset_caret();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let stop = {
            let Some(mut engine) = self.field_engine(field, &mut text) else {
                return;
            };
            engine.with_edit(term_ui::edit_run_for_key(ks), |edit| {
                match ks.key.to_ascii_lowercase().as_str() {
                    "a" if cmd => edit.select_all(),
                    name @ ("c" | "x") if cmd => {
                        if !field.is_password() {
                            edit.copy(name == "x", cx);
                        }
                    }
                    "left" | "arrowleft" => edit.move_left(shift, cmd),
                    "right" | "arrowright" => edit.move_right(shift, cmd),
                    "home" => edit.move_to(term_ui::line_start(edit.text, *edit.cursor), shift),
                    "end" => edit.move_to(term_ui::line_end(edit.text, *edit.cursor), shift),
                    // Fields are edited as one line: vertical arrows only collapse the selection.
                    "up" | "arrowup" | "down" | "arrowdown" => edit.move_to(*edit.cursor, shift),
                    name => {
                        let replacement = if cmd && name == "v" {
                            cx.read_from_clipboard().and_then(|v| v.text())
                        } else if !cmd && !ks.modifiers.alt {
                            ks.key_char.clone()
                        } else {
                            None
                        };
                        if let Some(value) = replacement {
                            let value = value.lines().next().unwrap_or("").to_owned();
                            if !field.accepts_edit(edit.text.len(), edit.selection().len(), &value) {
                                return true;
                            }
                            edit.insert(&value);
                        } else if name == "backspace" || name == "delete" {
                            edit.delete(name == "delete", cmd);
                        }
                    }
                }
                false
            })
        };
        if stop {
            cx.stop_propagation();
            return;
        }
        self.ime_set_text(cx, std::mem::take(&mut *text));
        self.clear_field_marked(field);
        self.reset_caret();
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::shell) fn handle_text_input_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        // Printable keys are already handled here; prevent the platform's
        // text-input fallback from inserting the same character a second time.
        term_ui::event::guard_plain_text(
            self.active_input != ActiveTextInput::None,
            ks,
            cx,
        );
        if matches!(self.dialog_state.window_dialog, Some(WindowDialog::Exit)) {
            if term_ui::event::is_escape_key(ks) {
                self.cancel_window_dialog(window, cx);
            } else if term_ui::event::is_enter_key(ks) {
                self.submit_window_dialog(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.ssh_prompt.is_some() {
            if term_ui::event::is_escape_key(ks) {
                self.respond_ssh_prompt(false, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.dialog_state.window_dialog.is_some() {
            if term_ui::event::is_escape_key(ks) {
                self.cancel_window_dialog(window, cx);
                cx.stop_propagation();
            } else if term_ui::event::is_enter_key(ks) {
                self.submit_window_dialog(window, cx);
                cx.stop_propagation();
            } else if self.active_input == ActiveTextInput::WindowName {
                self.edit_field_key(ks, cx);
            }
            return;
        }
        if term_ui::event::is_escape_key(ks) {
            if self.has_open_popover() {
                self.close_popovers();
                cx.notify();
                return;
            }
            self.commit_number_edit(cx);
            self.active_input = ActiveTextInput::None;
            self.active_value = None;
            if self.layout.active_modal.is_some() {
                self.close_modal_window(cx);
            }
            if let Some(tab) = self.tabs.get(self.active_tab_idx) {
                let fh = tab.primary_view.read(cx).focus_handle.clone();
                window.focus(&fh, cx);
            }
            cx.notify();
            return;
        }

        // Value-control undo: only with no text/number field active (the
        // focused control is a value control, or none). Text fields keep
        // precedence while active; with neither active the chord falls
        // through (e.g. to the terminal's suspend).
        if term_ui::event::is_redo_key(ks)
            && self.active_input == ActiveTextInput::None
            && self.redo_active_value(cx)
        {
            cx.stop_propagation();
            return;
        }
        if term_ui::event::is_undo_key(ks)
            && self.active_input == ActiveTextInput::None
            && self.undo_active_value(cx)
        {
            cx.stop_propagation();
            return;
        }

        if self.active_input == ActiveTextInput::None && self.layout.active_modal.is_none() {
            return;
        }
        self.reset_caret();

        let clip_paste = if (ks.modifiers.control || ks.modifiers.platform)
            && ks.key.eq_ignore_ascii_case("v")
        {
            cx.read_from_clipboard().and_then(|it| it.text())
        } else {
            None
        };

        if self.active_input != ActiveTextInput::None
            && !matches!(self.active_input, ActiveTextInput::NumberField(_))
        {
            self.edit_field_key(ks, cx);
            return;
        }

        if let ActiveTextInput::NumberField(field_id) = self.active_input {
            self.handle_number_key(field_id, ks, clip_paste, cx);
            cx.stop_propagation();
        }
    }
}
