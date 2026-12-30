use std::rc::Rc;

use super::*;

impl MainView {
    pub(in crate::shell) fn render_status_bar(
        &self,
        win_w: f32,
        cx: &mut Context<Self>,
    ) -> term_ui::shell::StatusBar<()> {
        let m = &self.theme.metrics;

        let theme_icon = match self.layout.theme_mode {
            ThemeMode::Dark => IconName::Moon,
            ThemeMode::Light => IconName::Sun,
            ThemeMode::Gold => IconName::Crown,
        };

        if self
            .scrolls
            .status_workspace_active
            .replace(Some(self.current_window))
            != Some(self.current_window)
        {
            self.scrolls
                .status_workspace_scroll
                .scroll_to_item(self.current_window);
        }

        let host = cx.entity();
        let theme_host = host;

        term_ui::shell::StatusBar {
            message: i18n(&self.status_message).to_owned().into(),
            badge: None,
            size_text: String::new(),
            cursor_text: String::new(),
            key_mode_label: SharedString::new(""),
            key_mode_tip: SharedString::new(""),
            lock_tip: i18n("lock.screen_tip")
                .to_owned()
                .into(),
            theme_icon,
            theme_tip: i18n_args(
                "theme.switch_tip",
                &[(
                    "theme",
                    i18n(if self.layout.theme_mode == ThemeMode::Gold {
                        "theme.gold_name"
                    } else {
                        self.layout.theme_mode.label()
                    }),
                )],
            ),
            workspaces: if self.windows.len() > 1 {
                self.windows
                    .iter()
                    .enumerate()
                    .map(|(idx, item)| term_ui::shell::WorkspaceChip {
                        name: item.name.clone().into(),
                        active: idx == self.current_window,
                    })
                    .collect()
            } else {
                Vec::new()
            },
            workspace_scroll: self.scrolls.status_workspace_scroll.clone(),
            width: win_w,
            height: m.status_bar_height,
            on_workspace_click: Rc::new(move |_idx, _clicks, _window, _cx| {}),
            on_workspace_context: Rc::new(move |_idx, _pos, _window, _cx| {}),
            on_workspace_drop: None,
            drag_highlight: None,
            on_key_mode_click: Rc::new(move |_window, _cx| {}),
            on_lock_click: Rc::new(move |_window, _cx| {}),
            on_lock_setup: Rc::new(move |_window, _cx| {}),
            on_theme_click: Rc::new(move |_window, cx| {
                let _ = theme_host.update(cx, |wb, cx| {
                    let next = wb.layout.theme_mode.next();
                    wb.set_theme_mode(next, cx);
                });
            }),
        }
    }
}
