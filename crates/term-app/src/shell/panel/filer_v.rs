//! Local and SFTP file browser UI.
//!
//! Filesystem targets, directory loading and navigation history live in
//! `term-filer`. This view only owns GPUI input entities, asynchronous result
//! handling, loading indicators and rendering.

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use term_filer::{FilerModel, LoadedDirectory, spawn_directory_load};
pub use term_filer::{FileEntry, FilerTarget, SftpConnection};
use term_i18n::{i18n, i18n_args};
use term_terminal::ConnectionProfile;
use term_ui::buttons::{Button, ButtonVariant};
use term_ui::forms::{Input, InputEvent, TextInput};
use term_ui::layout::{LayoutExt, h_stack, v_stack};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::tables::{TableColumn, table_cell, table_header, table_header_cell, table_row};
use term_ui::theme::{Theme as UiTheme, to_hsla};
use term_ui::typography::ui_text_size;

fn format_size(entry: &FileEntry) -> String {
    if entry.is_dir {
        return "-".to_owned();
    }
    let size = entry.size;
    if size < 1024 {
        format!("{size} B")
    } else if size < 1024 * 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else if size < 1024 * 1024 * 1024 {
        format!("{:.1} MB", size as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", size as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// A scrollable local/SFTP directory browser.
pub struct FilerView {
    model: FilerModel,
    path_input: Entity<TextInput>,
    scroll: ScrollHandle,
    loading: bool,
    error: Option<String>,
    load_generation: u64,
}

impl FilerView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let path_input = cx.new(|cx| {
            TextInput::new(cx).placeholder(i18n("filer.path_placeholder").to_owned())
        });
        let mut view = Self {
            model: FilerModel::new(),
            path_input,
            scroll: ScrollHandle::new(),
            loading: false,
            error: None,
            load_generation: 0,
        };
        view.sync_path_input(cx);
        cx.subscribe(&view.path_input, |this, _emitter, event, cx| {
            if matches!(*event, InputEvent::Submit) {
                let path = this.path_input.read(cx).text().trim().to_owned();
                this.navigate(&path, cx);
            }
        })
        .detach();
        view.request_load(cx);
        view
    }

    /// Follow a terminal profile. SSH profiles use SFTP; local PTY profiles use
    /// the local filesystem; other transports have no file browser.
    pub fn set_profile(&mut self, profile: &ConnectionProfile, cx: &mut Context<Self>) {
        if self.model.set_profile(profile) {
            self.sync_path_input(cx);
            self.request_load(cx);
        }
    }

    /// Set an explicit target, useful for embedders that do not use Explorer.
    pub fn set_target(
        &mut self,
        target: FilerTarget,
        path: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.model.set_target(target, path);
        self.sync_path_input(cx);
        self.request_load(cx);
    }

    fn sync_path_input(&self, cx: &mut App) {
        let value = self.model.path().to_owned();
        self.path_input.update(cx, move |input, cx| {
            input.set_text(&value, cx);
        });
    }

    pub fn navigate(&mut self, path: &str, cx: &mut Context<Self>) {
        let path = path.trim();
        if path.is_empty() {
            return;
        }
        if path == self.model.path() {
            self.request_load(cx);
            return;
        }
        self.model.navigate(path);
        self.request_load(cx);
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.model.go_back() {
            self.request_load(cx);
        }
    }

    fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.model.go_forward() {
            self.request_load(cx);
        }
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        let path = self.model.parent_path();
        self.navigate(&path, cx);
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        let path = self.model.home_path();
        self.navigate(&path, cx);
    }

    fn select_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.model.select(index) {
            cx.notify();
        }
    }

    fn open_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(entry) = self.model.entries().get(index).cloned() else {
            return;
        };
        if entry.is_dir {
            self.navigate(&entry.path, cx);
        } else {
            self.select_entry(index, cx);
        }
    }

    fn request_load(&mut self, cx: &mut Context<Self>) {
        // Invalidate an older request even when the new target is unsupported;
        // otherwise a late local/SFTP result could overwrite the new state.
        let generation = self.load_generation.wrapping_add(1);
        self.load_generation = generation;
        if matches!(self.model.target(), FilerTarget::Unsupported) {
            self.loading = false;
            self.model.clear_entries();
            self.error = Some(i18n("filer.unsupported").to_owned());
            cx.notify();
            return;
        }
        self.loading = true;
        self.error = None;
        self.model.clear_selection();
        cx.notify();

        let target = self.model.target().clone();
        let path = self.model.path().to_owned();
        let receiver = spawn_directory_load(target, path);

        cx.spawn(async move |weak: gpui::WeakEntity<Self>, cx| {
            let result = receiver.recv().await.unwrap_or_else(|_| {
                Err("Directory worker stopped before returning a listing".to_owned())
            });
            let _ = weak.update(cx, |this, cx| {
                if this.load_generation == generation {
                    this.apply_load(result, cx);
                }
            });
        })
        .detach();
    }

    fn apply_load(&mut self, result: Result<LoadedDirectory, String>, cx: &mut Context<Self>) {
        self.loading = false;
        match result {
            Ok(loaded) => {
                self.model.apply_load(loaded);
                self.error = None;
                self.sync_path_input(cx);
            }
            Err(error) => {
                self.model.clear_entries();
                self.error = Some(error);
            }
        }
        cx.notify();
    }

    fn columns() -> Vec<TableColumn> {
        vec![
            TableColumn::flex(i18n("filer.column.name").to_owned(), 100.0),
            TableColumn::fixed(i18n("filer.column.modified").to_owned(), 126.0),
            TableColumn::fixed(i18n("filer.column.type").to_owned(), 58.0),
            TableColumn::fixed(i18n("filer.column.size").to_owned(), 72.0).right_aligned(),
            TableColumn::fixed(i18n("filer.column.permissions").to_owned(), 100.0),
        ]
    }

    fn target_label(&self) -> String {
        match self.model.target() {
            FilerTarget::Local => i18n("filer.local").to_owned(),
            FilerTarget::Sftp(connection) => {
                format!("SFTP · {}", connection.endpoint())
            }
            FilerTarget::Unsupported => i18n("filer.unsupported").to_owned(),
        }
    }

    fn target_icon(&self) -> IconName {
        match self.model.target() {
            FilerTarget::Local => IconName::Folder,
            FilerTarget::Sftp(_) => IconName::Server,
            FilerTarget::Unsupported => IconName::Info,
        }
    }
}

impl Render for FilerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = UiTheme::get(cx).ui;
        let scroll = self.scroll.clone();

        let back_host = cx.weak_entity();
        let back = Button::new("filer-back", ButtonVariant::Ghost)
            .child("←".to_owned())
            .tooltip(i18n("filer.back").to_owned())
            .on_click(move |_, _, app| {
                let _ = back_host.update(app, |this, cx| this.go_back(cx));
            });
        let forward_host = cx.weak_entity();
        let forward = Button::new("filer-forward", ButtonVariant::Ghost)
            .child("→".to_owned())
            .tooltip(i18n("filer.forward").to_owned())
            .on_click(move |_, _, app| {
                let _ = forward_host.update(app, |this, cx| this.go_forward(cx));
            });
        let up_host = cx.weak_entity();
        let up = Button::new("filer-up", ButtonVariant::Ghost)
            .prefix(tinted_icon(IconName::ArrowUp, 14.0, to_hsla(ui.muted)))
            .tooltip(i18n("filer.up").to_owned())
            .on_click(move |_, _, app| {
                let _ = up_host.update(app, |this, cx| this.go_up(cx));
            });
        let home_host = cx.weak_entity();
        let home = Button::new("filer-home", ButtonVariant::Ghost)
            .prefix(tinted_icon(IconName::Home, 14.0, to_hsla(ui.muted)))
            .tooltip(i18n("filer.home").to_owned())
            .on_click(move |_, _, app| {
                let _ = home_host.update(app, |this, cx| this.go_home(cx));
            });
        let refresh_host = cx.weak_entity();
        let refresh = Button::new("filer-refresh", ButtonVariant::Ghost)
            .prefix(tinted_icon(IconName::Refresh, 14.0, to_hsla(ui.muted)))
            .tooltip(i18n("filer.refresh").to_owned())
            .on_click(move |_, _, app| {
                let _ = refresh_host.update(app, |this, cx| this.request_load(cx));
            });

        let toolbar = h_stack()
            .w_full()
            .h(px(30.0))
            .flex_shrink_0()
            .px(px(4.0))
            .gap(px(2.0))
            .child(back)
            .child(forward)
            .child(up)
            .child(home)
            .child(refresh)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(4.0))
                    .child(Input::new("filer-path", &self.path_input).w_full()),
            );

        let count = self.model.entries().len().to_string();
        let count_label = i18n_args("filer.items", &[("count", &count)]);
        let status = h_stack()
            .w_full()
            .h(px(24.0))
            .flex_shrink_0()
            .px(px(6.0))
            .gap(px(6.0))
            .child(tinted_icon(
                self.target_icon(),
                14.0,
                to_hsla(ui.filer_icon_ink),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ui_text(10.5, ui.muted)
                    .ellipsis_line()
                    .child(self.target_label()),
            )
            .child(div().ui_text(10.5, ui.muted).child(count_label));

        let columns = Self::columns();
        let header_cells: Vec<gpui::AnyElement> = columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                table_header_cell(
                    ("filer-column", index),
                    column,
                    cx,
                    ui_text_size(11.0),
                    false,
                    6.0,
                )
                .into_any_element()
            })
            .collect();
        let header = table_header("filer-table-header", cx).children(header_cells);

        let rows: Vec<gpui::AnyElement> = self
            .model
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let selected = self.model.selected() == Some(index);
                let background = if selected {
                    to_hsla(ui.filer_selected_bg)
                } else {
                    gpui::transparent_black()
                };
                let kind = if entry.is_symlink {
                    i18n("filer.kind.link").to_owned()
                } else if entry.is_dir {
                    i18n("filer.kind.directory").to_owned()
                } else {
                    i18n("filer.kind.file").to_owned()
                };
                let icon = if entry.is_dir {
                    IconName::Folder
                } else if entry.is_symlink {
                    IconName::FileLink
                } else {
                    IconName::File
                };
                table_row(("filer-row", index), 26.0, 6.0)
                    .px(px(6.0))
                    .bg(background)
                    .hover(|style| style.bg(to_hsla(ui.hover)))
                    .on_click(cx.listener(
                        move |this, event: &gpui::ClickEvent, _, cx| {
                            if event.click_count() > 1 {
                                this.open_entry(index, cx);
                            } else {
                                this.select_entry(index, cx);
                            }
                        },
                    ))
                    .child(
                        table_cell(&columns[0], ui_text_size(12.0)).child(
                            h_stack()
                                .w_full()
                                .gap(px(5.0))
                                .child(tinted_icon(
                                    icon,
                                    14.0,
                                    to_hsla(ui.filer_icon_ink),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .ellipsis_line()
                                        .child(entry.name.clone()),
                                ),
                        ),
                    )
                    .child(
                        table_cell(&columns[1], ui_text_size(11.0)).child(
                            entry.modified.clone().unwrap_or_else(|| "-".to_owned()),
                        ),
                    )
                    .child(table_cell(&columns[2], ui_text_size(11.0)).child(kind))
                    .child(
                        table_cell(&columns[3], ui_text_size(11.0)).child(format_size(entry)),
                    )
                    .child(
                        table_cell(&columns[4], ui_text_size(10.5))
                            .child(entry.permissions.clone()),
                    )
                    .into_any_element()
            })
            .collect();

        let mut body = v_stack().w_full().flex_shrink_0();
        if self.model.entries().is_empty() {
            if !self.loading {
                let message = self
                    .error
                    .clone()
                    .unwrap_or_else(|| i18n("filer.empty").to_owned());
                body = body.child(
                    div()
                        .w_full()
                        .p(px(16.0))
                        .ui_text(11.0, ui.muted)
                        .child(message),
                );
            }
        } else {
            body = body.children(rows);
        }
        if self.loading {
            body = body.child(
                div()
                    .w_full()
                    .px(px(6.0))
                    .py(px(4.0))
                    .ui_text(11.0, ui.muted)
                    .child(i18n("filer.loading")),
            );
        } else if !self.model.entries().is_empty()
            && let Some(error) = self.error.as_ref()
        {
            body = body.child(
                div()
                    .w_full()
                    .px(px(6.0))
                    .py(px(4.0))
                    .ui_text(11.0, ui.error_dot)
                    .child(error.clone()),
            );
        }

        div()
            .id("shell-filer")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(to_hsla(ui.panel))
            .child(toolbar)
            .child(status)
            .child(header)
            .child(
                div()
                    .id("filer-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(body),
            )
    }
}
