//! Shell connection explorer.
//!
//! The view owns the draft connection form; `term-explorer` owns the saved
//! connection list, validation and persistence. Transport credentials stay out
//! of `ConnectionProfile`; authentication is performed when a session opens.
//! Adding a connection emits [`ExplorerEvent::ConnectionAdded`], while clicking
//! an existing row emits [`ExplorerEvent::OpenConnection`]. The parent shell
//! decides how to turn either event into a terminal tab.

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use term_explorer::{
    ConnectionDraft, ExplorerError, ExplorerModel, blank_profile, default_port,
};
use term_i18n::i18n;
use term_persist::Store;
use term_terminal::{ConnectionProfile, TransportKind};
use term_ui::buttons::{Button, ButtonVariant};
use term_ui::forms::{Input, TextInput, form_label};
use term_ui::layout::{LayoutExt, h_stack, v_stack};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::{Theme as UiTheme, to_hsla};

/// Events emitted by the explorer to its parent shell.
#[derive(Clone, Debug)]
pub enum ExplorerEvent {
    /// A new profile was validated and added to the saved list.
    ConnectionAdded(ConnectionProfile),
    /// An existing saved profile was requested to open.
    OpenConnection(ConnectionProfile),
}

impl EventEmitter<ExplorerEvent> for ExplorerView {}

/// Entity-owned editors for all fields used by the connection form.
///
/// Keeping the editors as entities lets GPUI own focus, selection and IME
/// state. The explorer reads their values only when the user submits the form.
struct ConnectionForm {
    name: Entity<TextInput>,
    host: Entity<TextInput>,
    port: Entity<TextInput>,
    username: Entity<TextInput>,
    shell: Entity<TextInput>,
    cwd: Entity<TextInput>,
    device: Entity<TextInput>,
    baud_rate: Entity<TextInput>,
    data_bits: Entity<TextInput>,
    parity: Entity<TextInput>,
    stop_bits: Entity<TextInput>,
    flow_control: Entity<TextInput>,
}

impl ConnectionForm {
    fn new(cx: &mut Context<ExplorerView>) -> Self {
        Self {
            name: new_editor(cx, false),
            host: new_editor(cx, false),
            port: new_editor(cx, true),
            username: new_editor(cx, false),
            shell: new_editor(cx, false),
            cwd: new_editor(cx, false),
            device: new_editor(cx, false),
            baud_rate: new_editor(cx, true),
            data_bits: new_editor(cx, true),
            parity: new_editor(cx, false),
            stop_bits: new_editor(cx, true),
            flow_control: new_editor(cx, false),
        }
    }

    /// Replace every editor value with a consistent set of profile defaults.
    fn set_profile(&self, profile: &ConnectionProfile, cx: &mut App) {
        let draft = ConnectionDraft::from_profile(profile);
        set_input(&self.name, draft.name, cx);
        set_input(&self.host, draft.host, cx);
        set_input(&self.port, draft.port, cx);
        set_input(&self.username, draft.username, cx);
        set_input(&self.shell, draft.shell, cx);
        set_input(&self.cwd, draft.cwd, cx);
        set_input(&self.device, draft.device, cx);
        set_input(&self.baud_rate, draft.baud_rate, cx);
        set_input(&self.data_bits, draft.data_bits, cx);
        set_input(&self.parity, draft.parity, cx);
        set_input(&self.stop_bits, draft.stop_bits, cx);
        set_input(&self.flow_control, draft.flow_control, cx);
    }
}

fn new_editor(cx: &mut Context<ExplorerView>, digits: bool) -> Entity<TextInput> {
    cx.new(move |cx| {
        let mut editor = TextInput::new(cx);
        if digits {
            editor = editor.digits();
        }
        editor
    })
}

fn set_input(input: &Entity<TextInput>, value: String, cx: &mut App) {
    input.update(cx, move |editor, cx| {
        editor.set_text(&value, cx);
    });
}

fn input_value(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).text().trim().to_owned()
}

fn explorer_error_message(error: ExplorerError) -> String {
    let key = match error {
        ExplorerError::InvalidPort => "explorer.error.invalid_port",
        ExplorerError::InvalidSerial => "explorer.error.invalid_serial",
        ExplorerError::InvalidShell => "explorer.error.invalid_shell",
        ExplorerError::RequiredHost => "explorer.error.required_host",
        ExplorerError::RequiredDevice => "explorer.error.required_device",
        ExplorerError::InvalidBaudRate => "explorer.error.invalid_baud",
    };
    i18n(key).to_owned()
}

fn transport_icon(kind: TransportKind) -> IconName {
    match kind {
        TransportKind::Tty => IconName::Terminal,
        TransportKind::Ssh | TransportKind::Tcp | TransportKind::Telnet => IconName::Server,
        TransportKind::Serial => IconName::Serial,
    }
}

fn transport_label_key(kind: TransportKind) -> &'static str {
    match kind {
        TransportKind::Tty => "explorer.transport.local",
        TransportKind::Ssh => "terminal.location.ssh",
        TransportKind::Tcp => "explorer.transport.tcp",
        TransportKind::Serial => "terminal.location.serial",
        TransportKind::Telnet => "explorer.transport.telnet",
    }
}

/// A scrollable list of saved profiles and their add-connection form.
pub struct ExplorerView {
    model: ExplorerModel,
    form: ConnectionForm,
    transport: TransportKind,
    form_open: bool,
    error: Option<String>,
    scroll: ScrollHandle,
}

impl ExplorerView {
    /// Construct an in-memory explorer. The application can use
    /// [`ExplorerView::with_store`] to persist the list as well.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_store(None, cx)
    }

    /// Construct an explorer backed by the optional application store.
    pub fn with_store(store: Option<Store>, cx: &mut Context<Self>) -> Self {
        let model = ExplorerModel::new(store);
        let form = ConnectionForm::new(cx);
        form.set_profile(&blank_profile(TransportKind::Tty), cx);
        Self {
            model,
            form,
            transport: TransportKind::Tty,
            form_open: false,
            error: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// Saved profiles in their display order.
    pub fn profiles(&self) -> &[ConnectionProfile] {
        self.model.profiles()
    }

    fn select_transport(&mut self, kind: TransportKind, cx: &mut Context<Self>) {
        if self.transport == kind {
            return;
        }
        self.transport = kind;
        self.error = None;
        self.form.set_profile(&blank_profile(kind), cx);
        cx.notify();
    }

    fn toggle_form(&mut self, cx: &mut Context<Self>) {
        self.form_open = !self.form_open;
        self.error = None;
        cx.notify();
    }

    /// Read the current editors into a UI-independent draft. Validation and
    /// profile construction are handled by `term-explorer`.
    fn form_draft(&self, cx: &App) -> ConnectionDraft {
        ConnectionDraft {
            transport: self.transport,
            name: input_value(&self.form.name, cx),
            host: input_value(&self.form.host, cx),
            port: input_value(&self.form.port, cx),
            username: input_value(&self.form.username, cx),
            shell: input_value(&self.form.shell, cx),
            cwd: input_value(&self.form.cwd, cx),
            device: input_value(&self.form.device, cx),
            baud_rate: input_value(&self.form.baud_rate, cx),
            data_bits: input_value(&self.form.data_bits, cx),
            parity: input_value(&self.form.parity, cx),
            stop_bits: input_value(&self.form.stop_bits, cx),
            flow_control: input_value(&self.form.flow_control, cx),
        }
    }

    fn add_connection(&mut self, cx: &mut Context<Self>) {
        let draft = self.form_draft(cx);
        let profile = match self.model.add_connection(draft) {
            Ok(profile) => profile,
            Err(error) => {
                self.error = Some(explorer_error_message(error));
                cx.notify();
                return;
            }
        };
        let kind = profile.transport;
        self.form_open = false;
        self.error = None;
        self.form.set_profile(&blank_profile(kind), cx);
        cx.emit(ExplorerEvent::ConnectionAdded(profile));
        cx.notify();
    }

    fn open_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(profile) = self.model.select_profile(index) else {
            return;
        };
        cx.emit(ExplorerEvent::OpenConnection(profile));
        cx.notify();
    }

    fn delete_profile(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.model.delete_profile(index).is_none() {
            return;
        }
        cx.notify();
    }

    fn transport_button(
        &self,
        index: usize,
        kind: TransportKind,
        cx: &mut Context<Self>,
    ) -> Button {
        let ui = UiTheme::get(cx).ui;
        let selected = self.transport == kind;
        let variant = if selected {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Secondary
        };
        let ink = if selected {
            ui.primary_button_ink
        } else {
            ui.muted
        };
        let host = cx.weak_entity();
        Button::new(("explorer-transport", index), variant)
            .w_full()
            .prefix(tinted_icon(transport_icon(kind), 14.0, to_hsla(ink)))
            .child(i18n(transport_label_key(kind)).to_owned())
            .on_click(move |_, _, app| {
                let _ = host.update(app, |this, cx| this.select_transport(kind, cx));
            })
    }

    fn transport_picker(&self, cx: &mut Context<Self>) -> gpui::Div {
        let buttons: Vec<gpui::AnyElement> = TransportKind::ALL
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                self.transport_button(index, *kind, cx)
                    .into_any_element()
            })
            .collect();
        v_stack().w_full().gap(px(4.0)).children(buttons)
    }

    fn field(
        id: &'static str,
        label: &str,
        editor: &Entity<TextInput>,
        placeholder: &str,
        cx: &App,
    ) -> gpui::Div {
        v_stack()
            .w_full()
            .gap(px(4.0))
            .child(form_label(label.to_owned(), cx))
            .child(
                Input::new(id, editor)
                    .placeholder(placeholder.to_owned())
                    .w_full(),
            )
    }

    fn connection_form(&self, cx: &mut Context<Self>) -> gpui::Div {
        let ui = UiTheme::get(cx).ui;
        let mut form = v_stack().w_full().gap(px(8.0));
        form = form.child(
            div()
                .w_full()
                .ui_text(12.0, ui.ink)
                .child(i18n("explorer.form.title")),
        );
        form = form.child(self.transport_picker(cx));
        form = form.child(Self::field(
            "explorer-name",
            i18n("explorer.field.name"),
            &self.form.name,
            i18n("explorer.placeholder.name"),
            cx,
        ));

        match self.transport {
            TransportKind::Tty => {
                form = form.child(Self::field(
                    "explorer-shell",
                    i18n("explorer.field.shell"),
                    &self.form.shell,
                    i18n("explorer.placeholder.shell"),
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-cwd",
                    i18n("explorer.field.cwd"),
                    &self.form.cwd,
                    i18n("explorer.placeholder.cwd"),
                    cx,
                ));
            }
            TransportKind::Ssh => {
                form = form.child(Self::field(
                    "explorer-host",
                    i18n("explorer.field.host"),
                    &self.form.host,
                    i18n("explorer.placeholder.host"),
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-port",
                    i18n("explorer.field.port"),
                    &self.form.port,
                    "22",
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-username",
                    i18n("explorer.field.username"),
                    &self.form.username,
                    i18n("explorer.placeholder.username"),
                    cx,
                ));
            }
            TransportKind::Tcp | TransportKind::Telnet => {
                form = form.child(Self::field(
                    "explorer-host",
                    i18n("explorer.field.host"),
                    &self.form.host,
                    i18n("explorer.placeholder.host"),
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-port",
                    i18n("explorer.field.port"),
                    &self.form.port,
                    &default_port(self.transport).to_string(),
                    cx,
                ));
            }
            TransportKind::Serial => {
                form = form.child(Self::field(
                    "explorer-device",
                    i18n("explorer.field.device"),
                    &self.form.device,
                    i18n("explorer.placeholder.device"),
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-baud-rate",
                    i18n("explorer.field.baud_rate"),
                    &self.form.baud_rate,
                    "115200",
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-data-bits",
                    i18n("explorer.field.data_bits"),
                    &self.form.data_bits,
                    "8",
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-parity",
                    i18n("explorer.field.parity"),
                    &self.form.parity,
                    "none / odd / even",
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-stop-bits",
                    i18n("explorer.field.stop_bits"),
                    &self.form.stop_bits,
                    "1",
                    cx,
                ));
                form = form.child(Self::field(
                    "explorer-flow-control",
                    i18n("explorer.field.flow_control"),
                    &self.form.flow_control,
                    "none / software / hardware",
                    cx,
                ));
            }
        }

        if let Some(error) = self.error.as_ref() {
            form = form.child(
                div()
                    .w_full()
                    .ui_text(11.0, ui.error_dot)
                    .child(error.clone()),
            );
        }

        let add_host = cx.weak_entity();
        let add = Button::new("explorer-add", ButtonVariant::Primary)
            .prefix(tinted_icon(
                IconName::Plus,
                14.0,
                to_hsla(ui.primary_button_ink),
            ))
            .child(i18n("explorer.add").to_owned())
            .on_click(move |_, _, app| {
                let _ = add_host.update(app, |this, cx| this.add_connection(cx));
            });
        let cancel_host = cx.weak_entity();
        let cancel = Button::new("explorer-cancel", ButtonVariant::Secondary)
            .child(i18n("explorer.cancel").to_owned())
            .on_click(move |_, _, app| {
                let _ = cancel_host.update(app, |this, cx| this.toggle_form(cx));
            });
        form.child(
            h_stack()
                .w_full()
                .gap(px(8.0))
                .child(add)
                .child(cancel),
        )
    }

    fn connection_row(
        &self,
        index: usize,
        profile: &ConnectionProfile,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let ui = UiTheme::get(cx).ui;
        let selected = self.model.selected_id() == Some(profile.id.as_str());
        let background = if selected {
            to_hsla(ui.active)
        } else {
            gpui::transparent_black()
        };
        let hover = to_hsla(ui.hover);
        let open_host = cx.weak_entity();
        let open = div()
            .id(("explorer-open", index))
            .flex_1()
            .min_w_0()
            .px(px(8.0))
            .py(px(6.0))
            .cursor_pointer()
            .bg(background)
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, app| {
                let _ = open_host.update(app, |this, cx| this.open_profile(index, cx));
            })
            .child(
                h_stack()
                    .w_full()
                    .gap(px(6.0))
                    .child(tinted_icon(
                        transport_icon(profile.transport),
                        15.0,
                        to_hsla(ui.muted),
                    ))
                    .child(
                        v_stack()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .ui_text(12.0, ui.ink)
                                    .ellipsis_line()
                                    .child(profile.name.clone()),
                            )
                            .child(
                                div()
                                    .ui_text(10.5, ui.muted)
                                    .ellipsis_line()
                                    .child(profile.endpoint()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .ui_text(9.0, ui.muted)
                            .child(profile.transport.badge()),
                    ),
            );
        let delete_host = cx.weak_entity();
        let delete = Button::new(("explorer-delete", index), ButtonVariant::Ghost)
            .prefix(tinted_icon(IconName::Trash, 14.0, to_hsla(ui.muted)))
            .tooltip(i18n("explorer.delete").to_owned())
            .on_click(move |_, _, app| {
                let _ = delete_host.update(app, |this, cx| this.delete_profile(index, cx));
            });
        h_stack()
            .w_full()
            .flex_shrink_0()
            .bg(background)
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .child(open)
            .child(delete)
    }
}

impl Render for ExplorerView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = UiTheme::get(cx).ui;
        let scroll = self.scroll.clone();
        let toggle_host = cx.weak_entity();
        let toggle = Button::new("explorer-toggle-form", ButtonVariant::Secondary)
            .prefix(tinted_icon(
                if self.form_open {
                    IconName::Close
                } else {
                    IconName::Plus
                },
                14.0,
                to_hsla(ui.muted),
            ))
            .child(
                i18n(if self.form_open {
                    "explorer.cancel"
                } else {
                    "explorer.add"
                })
                .to_owned(),
            )
            .on_click(move |_, _, app| {
                let _ = toggle_host.update(app, |this, cx| this.toggle_form(cx));
            });
        let header = h_stack()
            .w_full()
            .h(px(30.0))
            .flex_shrink_0()
            .px(px(8.0))
            .gap(px(6.0))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .child(
                div()
                    .ui_text(12.0, ui.ink)
                    .child(i18n("explorer.connections")),
            )
            .child(div().flex_1())
            .child(toggle);

        let mut sections: Vec<gpui::AnyElement> = Vec::new();
        if self.model.profiles().is_empty() {
            sections.push(
                div()
                    .w_full()
                    .px(px(8.0))
                    .py(px(16.0))
                    .ui_text(11.0, ui.muted)
                    .child(i18n("explorer.empty"))
                    .into_any_element(),
            );
        } else {
            for (index, profile) in self.model.profiles().iter().enumerate() {
                sections.push(self.connection_row(index, profile, cx).into_any_element());
            }
        }
        if self.form_open {
            sections.push(self.connection_form(cx).into_any_element());
        }

        div()
            .id("shell-explorer")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .h_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(to_hsla(ui.panel))
            .child(header)
            .child(
                div()
                    .id("shell-explorer-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(
                        v_stack()
                            .w_full()
                            .p(px(8.0))
                            .gap(px(10.0))
                            .children(sections),
                    ),
            )
    }
}
