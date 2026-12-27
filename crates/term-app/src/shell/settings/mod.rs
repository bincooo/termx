use super::*;

pub(in crate::shell) mod appearance;

fn settings_scheme_preview(
    theme: MetroThemeMode,
    path: &str,
    checked: Option<&(String, TerminalScheme)>,
    applied_path: Option<&str>,
    applied: Option<&TerminalScheme>,
) -> Option<TerminalScheme> {
    let path = path.trim();
    if path.is_empty() {
        return Some(MetroTheme::for_mode(theme).terminal);
    }
    checked
        .filter(|(checked_path, _)| checked_path == path)
        .map(|(_, scheme)| scheme.clone())
        .or_else(|| {
            (applied_path == Some(path))
                .then(|| applied.cloned())
                .flatten()
        })
}

#[cfg(test)]
pub(in crate::shell) fn settings_button_probe(
    probe: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> impl IntoElement {
    canvas(
        move |bounds, _, _| probe.set(Some(bounds)),
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl MetroDialogWindow {
    /// Ask for a directory without changing the application's file pane or saved settings.
    pub(in crate::shell) fn choose_log_directory(&mut self, cx: &mut Context<Self>) {
        if self.log_folder_choosing {
            return;
        }
        self.log_folder_choosing = true;
        let result = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择目录".into()),
        });
        cx.spawn(async move |weak, cx| {
            let selection: Result<Option<std::path::PathBuf>, String> = match result.await {
                Ok(Ok(Some(paths))) => Ok(paths.into_iter().next()),
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => {
                    #[cfg(target_os = "linux")]
                    {
                        let _ = error;
                        cx.background_executor()
                            .spawn(async move { term_filer::choose_directory_with_zenity() })
                            .await
                    }
                    #[cfg(not(target_os = "linux"))]
                    {
                        let _ = error;
                        Err("无法打开系统目录选择器".into())
                    }
                }
                Err(_) => Err("目录选择窗口已关闭".into()),
            };
            let _ = weak.update(cx, |this, cx| {
                this.log_folder_choosing = false;
                this.workbench.update(cx, |wb, wcx| {
                    if wb.layout.active_modal != Some(ActiveModal::LogSettings) {
                        return;
                    }
                    match selection {
                        Ok(Some(dir)) => {
                            match wb.logger.path_in_selected_directory(&wb.log_draft, &dir) {
                                Ok(path) => {
                                    wb.commit_number_edit(wcx);
                                    wb.log_draft.path = path;
                                    wb.active_input = ActiveTextInput::None;
                                    wb.log_error.clear();
                                }
                                Err(error) => wb.log_error = format!("选择目录失败：{error}"),
                            }
                        }
                        Ok(None) => {}
                        Err(error) => wb.log_error = format!("无法选择目录：{error}"),
                    }
                    wcx.notify();
                });
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn terminal_theme_choice(path: &str) -> TerminalThemeChoice {
        let label = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(path)
            .to_owned();
        let (scheme, error) = match Workbench::read_terminal_scheme(path) {
            Ok(scheme) => (scheme, None),
            Err(error) => (None, Some(error)),
        };
        TerminalThemeChoice {
            path: path.to_owned(),
            label,
            scheme,
            error,
        }
    }

    /// Read the upstream-compatible black/white theme directory. No file is modified.
    pub(in crate::shell) fn refresh_terminal_themes(&mut self, cx: &mut Context<Self>) {
        let wb = self.workbench.read(cx);
        let theme = wb.preferences_draft.theme;
        let current = wb.preferences_draft.terminal_scheme_path.trim().to_owned();
        let mut choices = vec![TerminalThemeChoice {
            path: String::new(),
            label: i18n("Default").to_owned(),
            scheme: Some(MetroTheme::for_mode(theme).terminal),
            error: None,
        }];
        let folder = if theme == MetroThemeMode::Light {
            "white"
        } else {
            "black"
        };
        let dir = dirs::home_dir().map(|home| home.join(term_core::PERSISTENCE_DIR_NAME).join("themes").join(folder));
        if let Some(dir) = dir {
            if let Err(error) = std::fs::create_dir_all(&dir) {
                self.scheme_error = Some((
                    current.clone(),
                    format!("Cannot read the themes folder: {error}"),
                ));
            } else if let Ok(entries) = std::fs::read_dir(&dir) {
                let mut paths: Vec<_> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|path| {
                        path.extension()
                            .and_then(|s| s.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("itermcolors"))
                            && path.is_file()
                            && !is_builtin_terminal_theme_path(path)
                    })
                    .take(256)
                    .collect();
                paths.sort_by_cached_key(|p| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                });
                for path in paths {
                    let Some(path) = path.to_str() else { continue };
                    choices.push(Self::terminal_theme_choice(path));
                }
            }
        }
        // Preserve legacy saved paths rather than silently discarding a user's existing choice.
        if !current.is_empty() && !choices.iter().any(|choice| choice.path == current) {
            choices.push(Self::terminal_theme_choice(&current));
        }
        self.terminal_colors_highlight = choices
            .iter()
            .position(|choice| choice.path == current)
            .unwrap_or(0);
        self.terminal_theme_choices = choices;
        self.terminal_theme_scroll
            .scroll_to_item(self.terminal_colors_highlight);
    }

    pub(in crate::shell) fn select_terminal_colors(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(choice) = self.terminal_theme_choices.get(index).cloned() else {
            return;
        };
        self.terminal_colors_select_open = false;
        self.scheme_error = choice.error.map(|error| (choice.path.clone(), error));
        self.scheme_preview = choice.scheme.map(|scheme| (choice.path.clone(), scheme));
        self.workbench.update(cx, |wb, wcx| {
            wb.commit_number_edit(wcx);
            let old = wb.preferences_draft.terminal_scheme_path.clone();
            if old != choice.path {
                wb.record_value_change(ValueField::PrefTerminalScheme, ValueUndo::Text(old));
            }
            wb.preferences_draft.terminal_scheme_path = choice.path;
            wb.active_input = ActiveTextInput::None;
            wcx.notify();
        });
        cx.notify();
    }

    pub(in crate::shell) fn render_log_settings_body(
        &self,
        focus: CaretFocus,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let wb = self.workbench.read(cx);
        let ui = wb.theme.ui;
        let draft = wb.log_draft.clone();
        let log_path_focused = wb.field_focused(focus, ActiveTextInput::LogPath);
        let menu_open = wb.log_level_open;
        let error = wb.log_error.clone();
        let muted = to_hsla(ui.muted);
        let label = |name: &'static str| FormLabel::new(i18n(name), &ui);
        let hint = |name: &'static str| FormHint::new(i18n(name), &ui);
        let format_button = |id: &'static str, name: &'static str, format: LogFormat| {
            let selected = draft.format == format;
            SegmentedOption::new(id, selected, true, &ui)
                .on_click(cx.listener(move |this, _, _, dcx| {
                    this.workbench.update(dcx, |wb, wcx| {
                        wb.commit_number_edit(wcx);
                        let old = wb.log_draft.format;
                        if old != format {
                            wb.record_value_change(ValueField::LogFormatSeg, ValueUndo::LogFormat(old));
                            wb.log_draft.format = format;
                        }
                        wb.log_level_open = false;
                        wcx.notify();
                    });
                }))
                .child(i18n(name))
        };
        Dialog::new(&ui)
            .scroll("log-settings-scroll")
                .track_scroll(&self.scroll_handle)
                .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| this.dismiss_dialog_select_popups(cx)))
                .child(div().flex().flex_col().gap(px(4.0)).child(label("Log level").h(px(16.0)))
                    .child({
                        let dlg = cx.entity();
                        Select::new("log-level-toggle", draft.level.label(), &ui)
                            .open(menu_open)
                            .bounds_sink(self.log_select_bounds.clone())
                            .options(
                                LogLevel::ALL
                                    .into_iter()
                                    .map(|level| {
                                        let mut option =
                                            SelectOption::new(level, level.label());
                                        if level == draft.level {
                                            option = option.trailing(div().child("\u{2713}"));
                                        }
                                        option
                                    })
                                    .collect(),
                            )
                            .selected_value(draft.level)
                            .on_trigger_click(cx.listener(|this, _, _, dcx| {
                                this.workbench.update(dcx, |wb, wcx| {
                                    wb.commit_number_edit(wcx);
                                    wb.focus_value(ValueField::LogLevelSelect);
                                    wb.log_level_open = !wb.log_level_open;
                                    wcx.notify();
                                });
                                dcx.notify();
                            }))
                            .on_select(move |level: &LogLevel, _, cx| {
                                let level = *level;
                                dlg.update(cx, |dlg, dcx| {
                                    dlg.workbench.update(dcx, |wb, wcx| {
                                        let old = wb.log_draft.level;
                                        if old != level {
                                            wb.record_value_change(ValueField::LogLevelSelect, ValueUndo::LogLevel(old));
                                        }
                                        wb.log_draft.level = level;
                                        wb.log_level_open = false;
                                        wcx.notify();
                                    });
                                    dcx.notify();
                                });
                            })
                    })
                    .child(hint("Minimum level written to the log file.")))
                .child(FormField::new(&ui).label(i18n("Log file")).hint(i18n("Default: ~/.termx.d/logs/metroterm.log"))
                    .child(div().flex().gap(px(4.0))
                        .child(form_field_surface(div().id("log-path").relative().flex_1().min_w_0().h(px(26.0)).px(px(METRO_INPUT_INSET)), &ui, log_path_focused)
                            .when(log_path_focused, |el| el.child(ime::anchor(cx.entity(), self.focus_handle.clone())))
                            .flex().items_center().overflow_hidden().cursor_text()
                            .on_click(cx.listener(|this, _, window, dcx| { window.focus(&this.focus_handle, dcx); this.workbench.update(dcx, |wb, wcx| { wb.commit_number_edit(wcx); wb.active_input=ActiveTextInput::LogPath; wb.reset_field_selection(ActiveTextInput::LogPath, &*wcx); wb.log_level_open=false; wb.reset_caret(); wcx.notify(); }); }))
                            .child(wb.text_field(focus, ActiveTextInput::LogPath, draft.path.clone(), if draft.path.is_empty() && !log_path_focused { "留空使用默认路径".to_string() } else { draft.path.clone() }, 0, self.workbench.clone(), self.focus_handle.clone())))
                        .child(Button::secondary("log-open-folder", &ui).px(px(0.0)).w(px(26.0)).h(px(26.0)).on_click(cx.listener(|this, _, _, dcx| this.choose_log_directory(dcx))).leading_icon(IconName::Folder, 15.0, to_hsla(ui.ink))))
                    )
                .child(FormField::new(&ui).label(i18n("Log format"))
                    .child(SegmentedGroup::new(&ui)
                        .child(format_button("log-format-text", "Text", LogFormat::Text))
                        .child(format_button("log-format-json", "JSON lines", LogFormat::Json)))
                    .child(div().px(px(8.0)).py(px(4.0)).bg(to_hsla(ui.control_bg)).text_size(term_ui::ui_text_size(10.0)).text_color(muted)
                        .child(if draft.format==LogFormat::Text { "2026-11-25 12:00:00.000 INFO  [app] 应用启动" } else { "{\"time\":\"…\",\"level\":\"INFO\",\"target\":\"app\",\"message\":\"应用启动\"}" })))
                .child(div().flex().gap(px(10.0))
                    .child(div().flex_1().min_w_0()
                        .child(FormField::new(&ui).label(i18n("File size limit (MB)")).hint(i18n("0 disables rotation; maximum 1024 MB."))
                            .child(self.render_dialog_number_input(focus, "log-size", 96.0, 26.0, draft.max_size_mb.to_string(), None, draft.max_size_mb==0, draft.max_size_mb>=1024, &ui,
                                |wb, d, wcx| { wb.log_draft.max_size_mb=(wb.log_draft.max_size_mb as i32+d).clamp(0,1024) as u32; wcx.notify(); }, cx))))
                    .child(div().flex_1().min_w_0()
                        .child(FormField::new(&ui).label(i18n("Retained files")).hint(i18n("Keep 0–20 rotated files."))
                            .child(self.render_dialog_number_input(focus, "log-keep", 96.0, 26.0, draft.keep.to_string(), None, draft.keep==0, draft.keep>=20, &ui,
                                |wb, d, wcx| { wb.log_draft.keep=(wb.log_draft.keep as i32+d).clamp(0,20) as u32; wcx.notify(); }, cx)))))
                .child(hint("Logs application and session events, not terminal input or output."))
                .when(!error.is_empty(), |el| el.child(div().text_size(term_ui::ui_text_size(11.0)).text_color(to_hsla(ui.ink)).child(error)))
                .scrollbar(self.render_dialog_scrollbar(&ui, cx))
            .footer(DialogFooter::new(&ui)
                .child(Button::secondary("log-cancel", &ui).on_click(cx.listener(|this, _, window, dcx| this.close_self(window, dcx))).child(i18n("Cancel")))
                .child(Button::primary("log-save", &ui).on_click(cx.listener(|this, _, window, dcx| {
                    let saved = this.workbench.update(dcx, |wb, wcx| {
                        wb.commit_number_edit(wcx);
                        match wb.logger.configure_with(wb.log_draft.clone(), |settings| {
                            Workbench::persist_log_settings(settings)
                                .map_err(std::io::Error::other)
                        }) {
                            Ok(()) => { wb.log_error.clear(); wb.status_message="日志设置已保存".into(); if let Err(err)=wb.logger.record(LogLevel::Info,"app","日志设置已更新") { wb.log_error=format!("日志写入失败：{err}"); wcx.notify(); return false; } wcx.notify(); true },
                            Err(err) => {wb.log_error=format!("保存失败：{err}"); wcx.notify(); false}
                        }
                    });
                    if saved { this.close_self(window, dcx); }
                })).child(i18n("Save")).trailing_icon(IconName::ArrowRight, 14.0, to_hsla(ui.primary_button_ink))))
    }

    /// Editable select: the value area uses the standard text editor while the arrow
    /// opens the font menu; the font list refreshes when the menu opens.
    fn render_font_select(
        &self,
        focus: CaretFocus,
        ui_font: bool,
        ui: &UiTokens,
        cx: &mut Context<Self>,
    ) -> Select<Option<String>> {
        let wb = self.workbench.read(cx);
        let (field, value, open, bounds, id) = if ui_font {
            (
                ActiveTextInput::UiFont,
                wb.preferences_draft.ui_font.clone(),
                wb.ui_font_select_open,
                self.ui_font_select_bounds.clone(),
                "pref-ui-font-select",
            )
        } else {
            (
                ActiveTextInput::TerminalFont,
                wb.preferences_draft.terminal_font.clone(),
                wb.font_select_open,
                self.font_select_bounds.clone(),
                "pref-font-select",
            )
        };
        let text = value.clone().unwrap_or_default();
        let focused = wb.field_focused(focus, field);
        let display = if text.is_empty() && !focused {
            i18n("Default")
        } else {
            &text
        };
        let edit = wb.text_field(
            focus,
            field,
            text.clone(),
            display.to_owned(),
            0,
            self.workbench.clone(),
            self.focus_handle.clone(),
        );
        let dlg = cx.entity();
        let mut options: Vec<SelectOption<Option<String>>> =
            vec![SelectOption::new(None, i18n("Default").to_owned())];
        options.extend(
            self.font_picker_fonts
                .iter()
                .map(|name| SelectOption::new(Some(name.clone()), name.clone())),
        );
        let mut select = Select::new(id, "", ui)
            .editable(true)
            .focused(focused)
            .open(open)
            .height_limit(320.0)
            .bounds_sink(bounds)
            .scroll_state(self.font_select_scroll.clone())
            .options(options)
            .selected_opt(Some(value.clone()))
            .on_trigger_click(cx.listener(move |this, _, window, dcx| {
                let opened = this.workbench.update(dcx, |wb, wcx| {
                    wb.commit_number_edit(wcx);
                    wb.focus_value(if ui_font { ValueField::PrefUiFont } else { ValueField::PrefTerminalFont });
                    wb.active_input = ActiveTextInput::None;
                    let next = if ui_font {
                        !wb.ui_font_select_open
                    } else {
                        !wb.font_select_open
                    };
                    wb.ui_font_select_open = ui_font && next;
                    wb.font_select_open = !ui_font && next;
                    wcx.notify();
                    next
                });
                if opened {
                    // Register fonts dropped into ~/.termx.d/fonts/ since
                    // startup so they show up without restarting the app.
                    Workbench::load_user_fonts(dcx);
                    this.agent_sound_select_open = false;
                    this.terminal_colors_select_open = false;
                    if ui_font {
                        this.font_picker_fonts = window.text_system().all_font_names();
                        this.font_picker_fonts.sort_unstable();
                        this.font_picker_fonts.dedup();
                    } else {
                        this.font_picker_fonts = term_terminal::enumerate_terminal_fonts(window);
                    }
                }
                dcx.notify();
                dcx.stop_propagation();
            }))
            .on_select(move |value: &Option<String>, _, cx| {
                let value = value.clone();
                dlg.update(cx, |dlg, dcx| {
                    dlg.workbench.update(dcx, |wb, wcx| {
                        if ui_font {
                            let old = wb.preferences_draft.ui_font.clone();
                            if old != value {
                                wb.record_value_change(ValueField::PrefUiFont, ValueUndo::OptText(old));
                            }
                            wb.preferences_draft.ui_font = value;
                        } else {
                            let old = wb.preferences_draft.terminal_font.clone();
                            if old != value {
                                wb.record_value_change(ValueField::PrefTerminalFont, ValueUndo::OptText(old));
                            }
                            wb.preferences_draft.terminal_font = value;
                        }
                        wb.font_select_open = false;
                        wb.ui_font_select_open = false;
                        wcx.notify();
                    });
                    dcx.notify();
                });
            });
        if focused {
            select = select.child(ime::anchor(cx.entity(), self.focus_handle.clone()));
        }
        select.child(edit)
    }

    pub(in crate::shell) fn render_settings_body(
        &self,
        focus: CaretFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let wb = self.workbench.read(cx);
        let ui = wb.theme.ui;
        let draft = wb.preferences_draft.clone();
        let audio_error = self.agent_sound_error.clone();
        #[cfg(test)]
        let audio_preview_probe = self.agent_sound_preview_bounds.clone();
        let scheme_error = self
            .scheme_error
            .as_ref()
            .filter(|(path, _)| path == draft.terminal_scheme_path.trim())
            .map(|(_, error)| error.clone());
        let scheme_preview = if scheme_error.is_some() {
            None
        } else {
            settings_scheme_preview(
                draft.theme,
                &draft.terminal_scheme_path,
                self.scheme_preview.as_ref(),
                wb.terminal_scheme_path.as_deref(),
                wb.terminal_scheme_custom.as_ref(),
            )
        };
        #[cfg(test)]
        let cancel_probe = self.preferences_cancel_bounds.clone();
        #[cfg(test)]
        let save_probe = self.preferences_save_bounds.clone();
        let (preview_font_family, _) =
            term_terminal::resolve_terminal_font_stack(window, draft.terminal_font.as_deref());
        let lock_has_password = wb.lock_state.lock_settings.has_password();
        let idle_lock_supported = wb.lock_state.idle_lock_supported;
        let lock_skip_prompt = draft.lock_skip_prompt;
        let mcp_phase = wb.mcp.phase;
        let mcp_error = wb.mcp.error.clone();
        let decoration_fallback =
            cfg!(target_os = "linux") && wb.native_titlebar != wb.native_decorations_active;
        let window_opacity_supported = wb.window_opacity_supported;
        let opacity_slider_bounds = self.opacity_slider_bounds.clone();
        #[cfg(test)]
        let ligatures_switch_probe = self.ligatures_switch_bounds.clone();
        let label = |text: &'static str| FormLabel::new(i18n(text).to_uppercase(), &ui);
        let unsupported = || FormHint::new(i18n("Not editable yet"), &ui);
        let section = FormSection::new;
        Dialog::new(&ui)
            .child(
                DialogContent::new()
                    .child(
                        DialogScrollContent::new("settings-scroll")
                            .track_scroll(&self.scroll_handle)
                            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                                // Any open select (including the editable font pickers) is
                                // anchored to its trigger; scrolling the outer list moves that
                                // trigger, so dismiss it like the basic selects do.
                                this.dismiss_dialog_select_popups(cx);
                            }))
                            .child(
                                FormField::new(&ui).label(i18n("Language").to_uppercase()).child(
                                    SegmentedGroup::new(&ui).children(
                                        [
                                            (Language::English, "English"),
                                            (Language::Chinese, "中文"),
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(
                                            |(i, (language, name))| {
                                                SegmentedOption::new(
                                                    ("pref-language", i),
                                                    draft.language == language,
                                                    true,
                                                    &ui,
                                                )
                                                .on_click(cx.listener(move |this, _, _, dcx| {
                                                    this.workbench.update(dcx, |wb, wcx| {
                                                        wb.commit_number_edit(wcx);
                                                        let old = wb.preferences_draft.language;
                                                        if old != language {
                                                            wb.record_value_change(ValueField::PrefLanguage, ValueUndo::Language(old));
                                                            wb.preferences_draft.language = language;
                                                        }
                                                        wcx.notify();
                                                    });
                                                }))
                                                .child(name)
                                            },
                                        ),
                                    ),
                                ),
                            )
                            .child(
                                FormField::new(&ui).label(i18n("Theme").to_uppercase()).child(
                                    SegmentedGroup::new(&ui).children(
                                        [MetroThemeMode::Light, MetroThemeMode::Dark, MetroThemeMode::Gold].into_iter().enumerate().map(
                                            |(i, mode)| {
                                                let text = match mode {
                                                    MetroThemeMode::Dark => "Dark",
                                                    MetroThemeMode::Light => "Light",
                                                    MetroThemeMode::Gold => "Gold",
                                                };
                                                SegmentedOption::new(
                                                    ("set-theme", i),
                                                    draft.theme == mode,
                                                    true,
                                                    &ui,
                                                )
                                                .gap(px(6.0))
                                                .when(mode == MetroThemeMode::Gold, |el| {
                                                    el.child(create_icon(
                                                        IconName::Crown,
                                                        14.0,
                                                        to_hsla(ColorRgba::rgb(0xd9b45a)),
                                                    ))
                                                })
                                                .on_click(cx.listener(move |this, _, _, dcx| {
                                                    this.workbench.update(dcx, |wb, wcx| {
                                                        wb.commit_number_edit(wcx);
                                                        let old = wb.preferences_draft.theme;
                                                        if old != mode {
                                                            wb.record_value_change(ValueField::PrefTheme, ValueUndo::Theme(old));
                                                            wb.preferences_draft.theme = mode;
                                                        }
                                                        wcx.notify();
                                                    });
                                                }))
                                                .child(i18n(text))
                                            },
                                        ),
                                    ),
                                ),
                            )
                            .child(
                                FormField::new(&ui).label(i18n("Terminal theme").to_uppercase())
                                    .child({
                                        let selected = if draft.terminal_scheme_path.trim().is_empty() {
                                            i18n("Default").to_owned()
                                        } else {
                                            std::path::Path::new(draft.terminal_scheme_path.trim()).file_stem()
                                                .and_then(|v| v.to_str()).unwrap_or(draft.terminal_scheme_path.trim()).to_owned()
                                        };
                                        let options: Vec<SelectOption<usize>> = self
                                            .terminal_theme_choices
                                            .iter()
                                            .cloned()
                                            .enumerate()
                                            .map(|(i, choice)| {
                                                let invalid = choice.error.is_some();
                                                let mut trailing = div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .flex_shrink_0();
                                                let mut has_trailing = false;
                                                if invalid {
                                                    has_trailing = true;
                                                    trailing = trailing.child(
                                                        div()
                                                            .text_size(term_ui::ui_text_size(10.0))
                                                            .text_color(to_hsla(ui.muted))
                                                            .child(i18n("Invalid or missing")),
                                                    );
                                                }
                                                if let Some(scheme) = &choice.scheme {
                                                    has_trailing = true;
                                                    trailing = trailing.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(2.0))
                                                            .px(px(4.0))
                                                            .h(px(17.0))
                                                            .bg(to_hsla(scheme.background))
                                                            .child(
                                                                div()
                                                                    .text_size(term_ui::ui_text_size(10.0))
                                                                    .text_color(to_hsla(scheme.foreground))
                                                                    .child("Aa"),
                                                            )
                                                            .children(scheme.ansi.iter().take(8).map(|color| {
                                                                div().w(px(6.0)).h(px(9.0)).bg(to_hsla(*color))
                                                            })),
                                                    );
                                                }
                                                let mut option = SelectOption::new(i, choice.label)
                                                    .row_gap(8.0)
                                                    .highlighted(i == self.terminal_colors_highlight);
                                                if has_trailing {
                                                    option = option.trailing(trailing);
                                                }
                                                option
                                            })
                                            .collect();
                                        let dlg = cx.entity();
                                        Select::new("terminal-colors-select", selected, &ui)
                                            .open(self.terminal_colors_select_open)
                                            .value_muted(draft.terminal_scheme_path.trim().is_empty())
                                            .bounds_sink(self.terminal_colors_bounds.clone())
                                            .scroll_state(SelectScrollState::new(
                                                self.terminal_theme_scroll.clone(),
                                            ))
                                            .height_limit(320.0)
                                            .options(options)
                                            .on_trigger_click(cx.listener(|this, _, _, dcx| {
                                                this.terminal_colors_select_open = !this.terminal_colors_select_open;
                                                if this.terminal_colors_select_open {
                                                    this.agent_sound_select_open = false;
                                                    this.workbench.update(dcx, |wb, wcx| { wb.commit_number_edit(wcx); wb.focus_value(ValueField::PrefTerminalScheme); wb.font_select_open = false; wb.ui_font_select_open = false; wcx.notify(); });
                                                    this.refresh_terminal_themes(dcx);
                                                }
                                                dcx.notify(); dcx.stop_propagation();
                                            }))
                                            .on_select(move |index: &usize, _, cx| {
                                                let index = *index;
                                                dlg.update(cx, |dlg, dcx| {
                                                    dlg.select_terminal_colors(index, dcx);
                                                });
                                            })
                                    })
                                    .when_some(scheme_error.clone(), |el, error| el.child(FormHint::new(error, &ui)))
                            .when_some(scheme_preview.clone(), |el, scheme| {
                                let ansi = scheme.ansi;
                                el.child(
                                    div()
                                        .child(i18n("Terminal preview"))
                                        .text_size(term_ui::ui_text_size(12.0))
                                        .text_color(to_hsla(ui.muted)),
                                )
                                    .child(
                                        FormPreview::new(&ui)
                                            .bg(to_hsla(scheme.background))
                                            .font_family(preview_font_family.clone())
                                            .text_size(px(draft.font_size_px))
                                            .text_color(to_hsla(scheme.foreground))
                                            .font_weight(if draft.bold_text {
                                                gpui::FontWeight::BOLD
                                            } else {
                                                gpui::FontWeight::NORMAL
                                            })
                                            .child("AaBbCc 00 1lI {}[] => 中文 ✓")
                                            .child(
                                                div().flex().flex_wrap().gap(px(3.0))
                                                    .children(ansi.into_iter().map(|color| {
                                                        div().w(px(14.0)).h(px(12.0)).bg(to_hsla(color))
                                                    })),
                                            ),
                                    )
                            })
                            )
                            .child(
                                section()
                                    .child(div().flex().justify_between().child(label("Title bar"))
                                        .when(!cfg!(target_os = "linux"), |el| el.child(unsupported())))
                                    .child(SegmentedGroup::new(&ui).children(
                                        [(false, "Frameless"), (true, "Native")].into_iter().enumerate().map(|(i, (native, name))| {
                                            SegmentedOption::new(("pref-titlebar", i), draft.native_titlebar == native, cfg!(target_os = "linux"), &ui)
                                                .when(cfg!(target_os = "linux"), |el| el.on_click(cx.listener(move |this, _, _, dcx| {
                                                    this.workbench.update(dcx, |wb, wcx| {
                                                        wb.commit_number_edit(wcx);
                                                        let old = wb.preferences_draft.native_titlebar;
                                                        if old != native {
                                                            wb.record_value_change(ValueField::PrefTitlebar, ValueUndo::Bool(old));
                                                            wb.preferences_draft.native_titlebar = native;
                                                        }
                                                        wcx.notify();
                                                    });
                                                })))
                                                .child(i18n(name))
                                        })
                                    ))
                                    .when(decoration_fallback, |el| el.child(FormHint::new(i18n("The window manager does not support the saved title bar style; a fallback is in use."), &ui))),
                            )
                            .child(
                                section()
                                    .child(div().flex().justify_between().child(label("Window opacity"))
                                        .when(!window_opacity_supported, |el| el.child(unsupported())))
                                    .child(div().h(px(26.0)).w_full().flex().items_center().gap(px(15.0))
                                        .child({
                                            let mut slider = Slider::new(
                                                "pref-window-opacity",
                                                f32::from(draft.window_opacity.clamp(30, 100) - 30) / 70.0,
                                                &ui,
                                            )
                                            .flex_1()
                                            .bounds_sink(opacity_slider_bounds.clone());
                                            if window_opacity_supported {
                                                slider = slider.on_mouse_down(cx.listener(move |this, ev: &MouseDownEvent, _, dcx| {
                                                    if let Some(bounds) = opacity_slider_bounds.get() {
                                                        let value = opacity::opacity_from_position(ev.position.x, bounds);
                                                        this.opacity_slider_dragging = true;
                                                        this.workbench.update(dcx, |wb, wcx| {
                                                            wb.commit_number_edit(wcx);
                                                            let old = wb.preferences_draft.window_opacity;
                                                            wb.record_value_change(ValueField::PrefOpacity, ValueUndo::U8(old));
                                                            wb.preferences_draft.window_opacity = value;
                                                            wcx.notify();
                                                        });
                                                        dcx.stop_propagation(); dcx.notify();
                                                    }
                                                }));
                                            }
                                            slider
                                        })
                                        .child(div().w(px(42.0)).text_size(term_ui::ui_text_size(12.0)).text_color(to_hsla(ui.muted))
                                            .child(format!("{}%", draft.window_opacity.clamp(30, 100)))))
                                    .when(window_opacity_supported, |el| el.child(FormHint::new(i18n("Requires an X11 compositor; changes preview immediately."), &ui)))
                                    .when(!window_opacity_supported, |el| el.child(FormHint::new(i18n("Window opacity is unavailable on this window system."), &ui))),
                            )
                            .child(
                                section()
                                    .child(label("Fonts"))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(12.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(FormField::new(&ui).label(i18n("Terminal font").to_uppercase())
                                                        .child(self.render_font_select(focus, false, &ui, cx)))
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(FormField::new(&ui).label(i18n("Interface font").to_uppercase())
                                                        .child(self.render_font_select(focus, true, &ui, cx)))
                                            ),
                                    )
                                    .child(
                                        FormPreview::new(&ui)
                                            .child(
                                                div()
                                                    .font_family(preview_font_family.clone())
                                                    .text_size(px(draft.font_size_px))
                                                    .font_weight(if draft.bold_text {
                                                        gpui::FontWeight::BOLD
                                                    } else {
                                                        gpui::FontWeight::NORMAL
                                                    })
                                                    .text_color(to_hsla(ui.ink))
                                                    .child("AaBbCc 00 1lI {}[] => 中文 ✓"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(term_ui::ui_text_size(11.0))
                                                    .text_color(to_hsla(ui.muted))
                                                    .child(i18n("Session · Preferences · Settings…")),
                                            ),
                                    ),
                            )
                            .child(
                                FormField::new(&ui).label(i18n("Bold text").to_uppercase())
                                    .child(
                                        SegmentedGroup::new(&ui).children(
                                            [(false, "Regular"), (true, "Bold")]
                                                .into_iter()
                                                .enumerate()
                                                .map(|(i, (value, name))| {
                                                    SegmentedOption::new(
                                                        ("pref-bold", i),
                                                        draft.bold_text == value,
                                                        true,
                                                        &ui,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, _, dcx| {
                                                            this.workbench.update(
                                                                dcx,
                                                                |wb, wcx| {
                                                                    wb.commit_number_edit(wcx);
                                                                    let old = wb.preferences_draft.bold_text;
                                                                    if old != value {
                                                                        wb.record_value_change(ValueField::PrefBold, ValueUndo::Bool(old));
                                                                        wb.preferences_draft.bold_text = value;
                                                                    }
                                                                    wcx.notify();
                                                                },
                                                            );
                                                        },
                                                    ))
                                                    .child(i18n(name))
                                                }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap(px(12.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(FormField::new(&ui).label(i18n("Terminal font size").to_uppercase())
                                                .child(self.render_dialog_number_input(
                                                focus,
                                                "pref-font-size",
                                                96.0,
                                                PREFERENCES_CONTROL_HEIGHT,
                                                format!("{:.0}", draft.font_size_px),
                                                Some("px"),
                                                draft.font_size_px <= 10.0,
                                                draft.font_size_px >= 24.0,
                                                &ui,
                                                |wb, delta, wcx| {
                                                    wb.preferences_draft.font_size_px =
                                                        (wb.preferences_draft.font_size_px
                                                            + delta as f32)
                                                            .clamp(10.0, 24.0);
                                                    wcx.notify();
                                                },
                                                cx,
                                            ))),
                                    )
                                    .child(div().flex_1().min_w_0().child(FormField::new(&ui).label(i18n("UI font size").to_uppercase()).child(self.render_dialog_number_input(
                                focus, "pref-ui-font-size", 96.0, PREFERENCES_CONTROL_HEIGHT,
                                draft.ui_font_size.to_string(), Some("px"),
                                draft.ui_font_size <= 10, draft.ui_font_size >= 16,
                                &ui,
                                |wb, delta, wcx| { wb.preferences_draft.ui_font_size = (wb.preferences_draft.ui_font_size as i32 + delta).clamp(10, 16) as u32; wcx.notify(); }, cx))))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(FormField::new(&ui).label(i18n("Scrollback lines").to_uppercase())
                                                .child(self.render_dialog_number_input(
                                                focus,
                                                "pref-scrollback",
                                                96.0,
                                                PREFERENCES_CONTROL_HEIGHT,
                                                draft.scrollback_lines.to_string(),
                                                None,
                                                draft.scrollback_lines <= 1_000,
                                                draft.scrollback_lines >= 200_000,
                                                &ui,
                                                |wb, delta, wcx| {
                                                    wb.preferences_draft.scrollback_lines =
                                                        (wb.preferences_draft.scrollback_lines
                                                            as i32
                                                            + delta * 1000)
                                                            .clamp(1_000, 200_000)
                                                            as u32;
                                                    wcx.notify();
                                                },
                                                cx,
                                            ))),
                                    )
                            )
                            .child(
                                section()
                                    .child(div().flex().items_center().justify_between()
                                        .child(label("Terminal font ligatures"))
                                        .child({
                                            let switch = Switch::new("pref-ligatures-switch", draft.ligatures, &ui).relative();
                                            #[cfg(test)]
                                            let switch = switch.child(settings_button_probe(ligatures_switch_probe));
                                            switch.on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| {
                                                wb.commit_number_edit(wcx);
                                                let old = wb.preferences_draft.ligatures;
                                                wb.record_value_change(ValueField::PrefLigatures, ValueUndo::Bool(old));
                                                wb.preferences_draft.ligatures = !old;
                                                wcx.notify();
                                            })))
                                        }))
                                    .child(FormHint::new(i18n("Off keeps strict monospace; on enables font ligatures."), &ui)),
                            )
                    .child(
                        FormField::new(&ui).label(i18n("Cursor style").to_uppercase())
                            .child(SegmentedGroup::new(&ui).children(
                                [
                                    (0u8, "Follow terminal"),
                                    (1u8, "Block"),
                                    (2u8, "Bar"),
                                    (3u8, "Underline"),
                                ]
                                .into_iter()
                                .enumerate()
                                .map(|(i, (value, name))| {
                                    SegmentedOption::new(
                                        ("pref-cursor-style", i),
                                        draft.cursor_style == value,
                                        true,
                                        &ui,
                                    )
                                    .on_click(cx.listener(move |this, _, _, dcx| {
                                        this.workbench.update(dcx, |wb, wcx| {
                                            wb.commit_number_edit(wcx);
                                            let old = wb.preferences_draft.cursor_style;
                                            if old != value {
                                                wb.record_value_change(ValueField::PrefCursorStyle, ValueUndo::U8(old));
                                                wb.preferences_draft.cursor_style = value;
                                            }
                                            wcx.notify();
                                        });
                                    }))
                                    .child(i18n(name))
                                }),
                            ))
                            .child(
                                div()
                                    .text_size(term_ui::ui_text_size(11.0))
                                    .text_color(to_hsla(ui.muted))
                                    .child(i18n(
                                        "Follow terminal lets DECSCUSR decide the shape.",
                                    )),
                            ),
                    )
                    .child(
                        section().child(div().flex().items_center().justify_between()
                            .child(label("Cursor blink"))
                            .child(Switch::new("pref-cursor-blink-switch", draft.cursor_blink, &ui)
                                .on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| {
                                    wb.commit_number_edit(wcx);
                                    let old = wb.preferences_draft.cursor_blink;
                                    wb.record_value_change(ValueField::PrefCursorBlink, ValueUndo::Bool(old));
                                    wb.preferences_draft.cursor_blink = !old;
                                    wcx.notify();
                                }))))),
                    )
                            .child(
                                section().child(div().flex().items_center().justify_between()
                                    .child(label("Agent tip sound"))
                                    .child(Switch::new("pref-agent-sound-switch", draft.agent_sound != crate::shell::agent::AgentSound::Off, &ui)
                                        .on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| {
                                            wb.commit_number_edit(wcx);
                                            let old = wb.preferences_draft.agent_sound;
                                            wb.record_value_change(ValueField::PrefAgentSoundSwitch, ValueUndo::AgentSound(old));
                                            wb.preferences_draft.agent_sound = if old == crate::shell::agent::AgentSound::Off { wb.preferences_draft.agent_sound_choice } else { crate::shell::agent::AgentSound::Off };
                                            wcx.notify();
                                        })))))
                                    .when(draft.agent_sound != crate::shell::agent::AgentSound::Off, |el| el
                                    .child(div().w_full().flex().items_center().gap(px(6.0))
                                        .child({
                                            let selected_sound = if draft.agent_sound == crate::shell::agent::AgentSound::Off { draft.agent_sound_choice } else { draft.agent_sound };
                                            let dlg = cx.entity();
                                            Select::new(
                                                "agent-sound-select",
                                                i18n(selected_sound.label()).to_owned(),
                                                &ui,
                                            )
                                            .open(self.agent_sound_select_open)
                                            .bounds_sink(self.agent_sound_select_bounds.clone())
                                            .flex_1()
                                            .min_w_0()
                                            .options(
                                                crate::shell::agent::AgentSound::SELECTABLE
                                                    .into_iter()
                                                    .enumerate()
                                                    .map(|(i, sound)| {
                                                        SelectOption::new(
                                                            sound,
                                                            i18n(sound.label()).to_owned(),
                                                        )
                                                        .highlighted(i == self.agent_sound_highlight)
                                                    })
                                                    .collect(),
                                            )
                                            .selected_value(selected_sound)
                                            .on_trigger_click(cx.listener(|this, _, _, dcx| {
                                                this.agent_sound_select_open = !this.agent_sound_select_open;
                                                if this.agent_sound_select_open {
                                                    this.terminal_colors_select_open = false;
                                                    this.agent_sound_highlight = crate::shell::agent::AgentSound::SELECTABLE.iter()
                                                        .position(|sound| { let draft = &this.workbench.read(dcx).preferences_draft; *sound == if draft.agent_sound == crate::shell::agent::AgentSound::Off { draft.agent_sound_choice } else { draft.agent_sound } }).unwrap_or(0);
                                                    this.workbench.update(dcx, |wb, wcx| {
                                                        wb.commit_number_edit(wcx); wb.focus_value(ValueField::PrefAgentSoundSelect); wb.font_select_open = false; wb.ui_font_select_open = false; wcx.notify();
                                                    });
                                                }
                                                dcx.notify(); dcx.stop_propagation();
                                            }))
                                            .on_select(move |sound: &crate::shell::agent::AgentSound, _, cx| {
                                                let sound = *sound;
                                                dlg.update(cx, |dlg, dcx| {
                                                    dlg.agent_sound_select_open = false;
                                                    dlg.agent_sound_error.clear();
                                                    dlg.workbench.update(dcx, |wb, wcx| {
                                                        let old_pair = (wb.preferences_draft.agent_sound_choice, wb.preferences_draft.agent_sound);
                                                        if old_pair.0 != sound {
                                                            wb.record_value_change(ValueField::PrefAgentSoundSelect, ValueUndo::AgentSoundPair(old_pair.0, old_pair.1));
                                                        }
                                                        wb.preferences_draft.agent_sound_choice = sound;
                                                        if wb.preferences_draft.agent_sound != crate::shell::agent::AgentSound::Off {
                                                            wb.preferences_draft.agent_sound = sound;
                                                        }
                                                        wcx.notify();
                                                    });
                                                    dcx.notify();
                                                });
                                            })
                                        })
                                        .child({
                                            let button = Button::secondary("agent-sound-preview", &ui).relative().gap(px(6.0));
                                            #[cfg(test)]
                                            let button = button.child(settings_button_probe(audio_preview_probe));
                                            button.on_click(cx.listener(|this, _, _, dcx| {
                                                let sound = this.workbench.read(dcx).preferences_draft.agent_sound_choice;
                                                this.agent_sound_error.clear();
                                                let result = crate::shell::agent::play(sound, true);
                                                dcx.notify();
                                                dcx.spawn(async move |weak, cx| {
                                                    if let Ok(Err(error)) = result.recv().await {
                                                        let _ = weak.update(cx, |this, cx| { this.agent_sound_error = error; cx.notify(); });
                                                    }
                                                }).detach();
                                            }))
                                            .child(create_icon(IconName::Play, 11.0, to_hsla(ui.muted)))
                                            .child(i18n("Play"))
                                        }))
                                    .child(FormHint::new(i18n("Played when an agent needs input or finishes its turn."), &ui))
                                    .when(!audio_error.is_empty(), |el| el.child(FormHint::new(i18n(&audio_error).to_owned(), &ui)))),
                            )
                            .child(
                                term_ui::Fieldset::new(i18n("Lock screen"), &ui).child(
                                                         section().child(div().flex().gap(px(12.0))
                                        .child(div().flex_1().min_w_0().child(FormField::new(&ui).label(i18n("Lock password").to_uppercase())
                                            .child(div().flex().items_center().child(div().flex_1().min_w_0().h(px(PREFERENCES_CONTROL_HEIGHT))
                                                .border_1().border_color(to_hsla(ui.control_line)).px(px(8.0)).flex().items_center()
                                                .text_color(to_hsla(ui.muted)).child(i18n(if lock_has_password { "Set" } else { "Not set" })))
                                                .child(Button::secondary("settings-lock-set", &ui).child(i18n("Set…"))
                                                    .on_click(cx.listener(|this, _, window, dcx| this.open_settings_lock_setup(window, dcx)))))))
                                        .child(div().flex_1().min_w_0().child(FormField::new(&ui).label(i18n("Auto lock after idle").to_uppercase())
                                            .when(idle_lock_supported, |el| el.child(self.render_dialog_number_input(
                                                focus, "pref-lock-idle", 96.0, PREFERENCES_CONTROL_HEIGHT, draft.lock_idle_minutes.to_string(), Some("min"),
                                                draft.lock_idle_minutes == 0, draft.lock_idle_minutes >= 1440,
                                                &ui,
                                                |wb, delta, wcx| { wb.preferences_draft.lock_idle_minutes = (i64::from(wb.preferences_draft.lock_idle_minutes) + i64::from(delta)).clamp(0, 1440) as u32; wcx.notify(); }, cx)))
                                            .when(!idle_lock_supported, |el| el.hint(i18n("Auto lock is unavailable on this window system."))))))
                                    .child(Checkbox::new("settings-lock-prompt", !lock_skip_prompt, i18n("Offer to set a password when locking without one"), &ui)
                                        .on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.preferences_draft.lock_skip_prompt; wb.record_value_change(ValueField::PrefLockPrompt, ValueUndo::Bool(old)); wb.preferences_draft.lock_skip_prompt = !old; wcx.notify(); }))))
                                    .child(FormHint::new(i18n("Auto lock: 0 = off. Keyboard and mouse activity reset the timer; terminal output does not. The lock protects this application, not the operating system."), &ui))),
                            )
                            .child(
                                section().child(div().flex().items_center().justify_between()
                                    .child(label("MCP server"))
                                    .child(Switch::new("pref-mcp-enabled-switch", draft.mcp.enabled, &ui)
                                        .on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| {
                                            wb.commit_number_edit(wcx);
                                            let old_enabled = wb.preferences_draft.mcp.enabled;
                                            let enabled = !old_enabled;
                                            if enabled && wb.preferences_draft.mcp.token.is_empty() {
                                                match term_mcp::McpConfig::generate_token() {
                                                    Ok(token) => wb.preferences_draft.mcp.token = token,
                                                    Err(error) => { wb.mcp.error = Some(error.to_owned()); wcx.notify(); return; }
                                                }
                                            }
                                            wb.record_value_change(ValueField::PrefMcpEnabled, ValueUndo::Bool(old_enabled));
                                            wb.preferences_draft.mcp.enabled = enabled;
                                            wcx.notify();
                                        })))))
                                    .when(draft.mcp.enabled, |el| el.child(
                                        section().border_1().border_color(to_hsla(ui.control_line)).p(px(12.0))
                                        .child(div().flex().gap(px(12.0)).child(
                                            div().flex_1().min_w_0().child(FormField::new(&ui).label(i18n("Access token").to_uppercase())
                                                .child(div().flex().w_full().items_center()
                                                    .child(div().flex_1().min_w_0().overflow_hidden().h(px(PREFERENCES_CONTROL_HEIGHT)).px(px(8.0))
                                                        .border_1().border_color(to_hsla(ui.control_line)).bg(to_hsla(ui.control_bg))
                                                        .flex().items_center().text_size(term_ui::ui_text_size(12.0))
                                                        .child(div().w_full().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(draft.mcp.token.clone())))
                                                    .child(Button::secondary("mcp-token-copy", &ui).child(i18n("Copy"))
                                                        .on_click(cx.listener(|this, _, _, dcx| {
                                                            let token = this.workbench.read(dcx).preferences_draft.mcp.token.clone();
                                                            if !token.is_empty() { dcx.write_to_clipboard(gpui::ClipboardItem::new_string(token)); }
                                                        })))
                                                    .child(Button::secondary("mcp-token-new", &ui).child(i18n("New"))
                                                        .on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| {
                                                            match term_mcp::McpConfig::generate_token() {
                                                                Ok(token) => wb.preferences_draft.mcp.token = token,
                                                                Err(error) => wb.mcp.error = Some(error.to_owned()),
                                                            }; wcx.notify();
                                                        })))))))
                                            .child(div().w(px(120.0)).flex_shrink_0().child(FormField::new(&ui).label(i18n("Port").to_uppercase())
                                                .child(self.render_dialog_number_input(focus, "pref-mcp-port", 120.0, PREFERENCES_CONTROL_HEIGHT,
                                                    draft.mcp.port.to_string(), None, draft.mcp.port <= 1, draft.mcp.port == u16::MAX,
                                                    &ui,
                                                    |wb, delta, wcx| { wb.preferences_draft.mcp.port = (i32::from(wb.preferences_draft.mcp.port) + delta).clamp(1, 65535) as u16; wcx.notify(); }, cx)))))
                                        .child(Checkbox::new("mcp-allow-write", draft.mcp.allow_write, i18n("Allow agents to type, open and arrange tabs"), &ui)
                                            .on_click(cx.listener(|this, _, _, dcx| this.workbench.update(dcx, |wb, wcx| { let old = wb.preferences_draft.mcp.allow_write; wb.record_value_change(ValueField::PrefMcpAllowWrite, ValueUndo::Bool(old)); wb.preferences_draft.mcp.allow_write = !old; wcx.notify(); }))))
                                        .child(SegmentedGroup::new(&ui).children(["Claude Code", "Codex", "Gemini CLI", "JSON"].into_iter().enumerate().map(|(i, name)| {
                                            SegmentedOption::new(("mcp-client", i), self.mcp_client_tab == i, true, &ui)
                                                .on_click(cx.listener(move |this, _, _, dcx| { this.mcp_client_tab = i; dcx.notify(); }))
                                                .child(name)
                                        })))
                                        .child({
                                            let token = &draft.mcp.token;
                                            let base = format!("http://127.0.0.1:{}", draft.mcp.port);
                                            let auth = format!("Bearer {token}");
                                            let snippet = match self.mcp_client_tab {
                                                0 => format!("claude mcp add --transport sse metroterm {base}/sse --header \"Authorization: {auth}\""),
                                                1 => format!("# ~/.codex/config.toml\n[mcp_servers.metroterm]\nurl = \"{base}/mcp\"\nhttp_headers = {{ Authorization = \"{auth}\" }}"),
                                                2 => serde_json::json!({"mcpServers":{"metroterm":{"url":format!("{base}/sse"),"headers":{"Authorization":auth}}}}).to_string(),
                                                _ => serde_json::json!({"mcpServers":{"metroterm":{"type":"sse","url":format!("{base}/sse"),"headers":{"Authorization":auth}}}}).to_string(),
                                            };
                                            let copy = snippet.clone();
                                            FormPreview::new(&ui).child(div().flex().items_start().gap(px(8.0))
                                                .child(div().flex_1().min_w_0().text_size(term_ui::ui_text_size(11.0)).child(snippet))
                                                .child(Button::secondary("mcp-snippet-copy", &ui).child(i18n("Copy"))
                                                    .on_click(cx.listener(move |_, _, _, dcx| dcx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()))))))
                                        })
                                    .child(FormHint::new(i18n("Applied when you save. When enabled, the server starts automatically on future launches."), &ui))
                                    .when(mcp_phase == mcp_control::Phase::Starting, |el| el.child(FormHint::new(i18n("MCP is starting"), &ui)))
                                    .when(mcp_phase == mcp_control::Phase::Running, |el| el.child(FormHint::new(i18n("MCP is running on localhost."), &ui)))))
                                    .when_some(mcp_error, |el, error: String| el.child(FormHint::new(i18n(&error).to_owned(), &ui))),
                            )
                    )
                    .child(self.render_dialog_scrollbar(&ui, cx)),
            )
            .when_some(self.settings_save_error.clone(), |el, error| el.child(FormHint::new(error, &ui)))
            .footer(
                DialogFooter::new(&ui)
                    .child({
                        let button = Button::secondary("preferences-cancel", &ui).relative();
                        #[cfg(test)]
                        let button = button.child(settings_button_probe(cancel_probe));
                        button.h(px(PREFERENCES_CONTROL_HEIGHT))
                            .px(px(14.0))
                            .on_click(
                                cx.listener(|this, _, window, dcx| this.close_self(window, dcx)),
                            )
                            .child(i18n("Cancel"))
                    })
                    .child({
                        let button = Button::primary("preferences-save", &ui).relative();
                        #[cfg(test)]
                        let button = button.child(settings_button_probe(save_probe));
                        button.h(px(PREFERENCES_CONTROL_HEIGHT))
                            .px(px(14.0))
                            .gap(px(7.0))
                            .on_click(cx.listener(|this, _, window, dcx| {
                                let scheme_error = this.workbench.update(dcx, |wb, wcx| {
                                    wb.commit_number_edit(wcx);
                                    wb.apply_preferences(wcx)
                                });
                                if let Some(error) = scheme_error {
                                    this.settings_save_error = Some(error.clone());
                                    let path = this.workbench.read(dcx)
                                        .preferences_draft.terminal_scheme_path.trim().to_owned();
                                    this.scheme_preview = None;
                                    this.scheme_error = Some((path, error));
                                    dcx.notify();
                                } else {
                                    this.close_self(window, dcx);
                                }
                            }))
                            .child(i18n("Save"))
                            .child(create_icon(
                                IconName::ArrowRight,
                                14.0,
                                to_hsla(ui.primary_button_ink),
                            ))
                    }),
            )
            .relative()
            .when(self.settings_lock_setup, |el| el.child(self.render_settings_lock_overlay(focus, &ui, cx)))
    }
}

#[cfg(test)]
mod settings_preview_tests {
    use super::*;

    #[test]
    fn scheme_preview_uses_draft_theme_and_rejects_stale_checked_paths() {
        for mode in MetroThemeMode::ALL {
            let expected = MetroTheme::for_mode(mode).terminal;
            assert_eq!(
                settings_scheme_preview(mode, "  ", None, None, None),
                Some(expected)
            );
        }
        let checked = ("/first.itermcolors".to_owned(), TerminalScheme::dark());
        let applied = TerminalScheme::light();
        assert_eq!(
            settings_scheme_preview(
                MetroThemeMode::Gold,
                " /first.itermcolors ",
                Some(&checked),
                None,
                None
            ),
            Some(checked.1.clone())
        );
        assert_eq!(
            settings_scheme_preview(
                MetroThemeMode::Gold,
                "/second.itermcolors",
                Some(&checked),
                Some("/second.itermcolors"),
                Some(&applied)
            ),
            Some(applied)
        );
        assert_eq!(
            settings_scheme_preview(
                MetroThemeMode::Dark,
                "/other.itermcolors",
                Some(&checked),
                None,
                None
            ),
            None
        );
    }
}
