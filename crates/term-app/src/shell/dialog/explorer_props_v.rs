//! New-connection dialog window (`SESSION / NEW CONNECTION`).
//!
//! Opened from the Explorer **New** button. This single file owns the
//! dialog's view state and maintenance: transport selection, every
//! field editor, serial device discovery, jump hosts, proxy choices
//! and the validation error. The field set, order and copy follow the
//! reference design on `feature/gpui` (`shell/dialog/connection`) —
//! segmented transport tabs, a label/host-or-shell-or-device row with
//! a port spinner, an editable TERM combo, per-transport serial
//! segmented choices, a username/authentication row with per-method
//! hints on SSH and username/password login rows on Telnet/TCP/
//! Serial, proxy and jump host sections, local-echo/SFTP toggles, a
//! folder select and a per-transport preview hint — reimplemented
//! here against this branch's model.
//!
//! Authentication differs by transport, following mainstream tools
//! (PuTTY, SecureCRT, Termius): SSH authenticates in-protocol, so
//! its form selects a method (agent, key file, password, keyboard-
//! interactive, GSSAPI) with the password or key-file detail that
//! method needs. Telnet, raw TCP services and serial consoles have
//! no protocol authentication — the remote login program prompts,
//! so their forms carry username/password prompt-response login
//! rows (one password editor per transport, persisted with the
//! profile like the SSH password; actually sending them on prompt
//! match for Telnet/TCP/Serial is a future transport feature, as in
//! SecureCRT's logon actions).
//!
//! Component provenance, in the order they were consulted:
//!
//! - **`term-ui` first**: the `Dialog` window shell, `Input` /
//!   `PasswordInput`, the `NumberInput` stepper fields, segmented
//!   controls, `Button`, `Checkbox` and `settings_fieldset` cover most
//!   of the form and are used directly.
//! - **Migrated from `ely-core`** (adapted into `term-ui` to its
//!   tokens and idioms): `Choice` / `Select` / `MultiSelect` and
//!   their floating popup machinery (`forms/select.rs`, from Ely's
//!   `forms/select.rs` + `forms/multi.rs` + `forms/options.rs`),
//!   `Combobox` (`forms/combobox.rs`, from Ely's `forms/combobox.rs`,
//!   free-text variant) and `FormField` / `form_error`
//!   (`forms/group.rs`, from Ely's `forms/structure.rs`). Ely's
//!   `NumberInput`/`Stepper` (value-owned floats), `Tabs` (panel
//!   switching) and `Switch` were evaluated and not migrated: term-ui
//!   already has the editor-backed number field, the segmented
//!   transport selector and checkbox toggles this form needs.
//! - **Self-implemented here**: the transport state machine, jump-hop
//!   list and inline custom-hop form logic, serial device discovery
//!   and the proxy-test stub — host behavior with no component
//!   counterpart in either library.
//!
//! Saving reads the editors into a `term_explorer::ConnectionDraft`
//! and hands it to [`ExplorerView::add_profile`], which validates,
//! persists and emits `ConnectionAdded`; the parent shell then opens
//! the new profile as a terminal tab ("Save and connect"). On a
//! validation error the window stays open and shows the message.
//!
//! The same dialog serves a session row's **Properties…** item in
//! edit mode: prefills from the profile, locks the transport tabs,
//! and saves back to that profile in place (no new terminal opens).
//!
//! Persisted with the profile: label, host/device, port, shell
//! (blank = system default), TERM, username, the serial settings,
//! the folder selection, authentication method, login password,
//! private-key path, proxy kind and credentials (the proxy password
//! only when its "remember" toggle is set), jump hosts, local echo
//! and the SFTP toggle. SSH connections apply the authentication
//! method, private-key path and jump hosts, and a saved SSH password
//! answers the first password prompt instead of opening the dialog.
//! "Test proxy" remains a stub, and SOCKS5/HTTP proxy credentials
//! are not yet applied to live connections.

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowOptions, div, px, size,
};
use term_explorer::{ConnectionDraft, ExplorerError, JumpHostDraft, default_port};
use term_i18n::i18n;
use term_terminal::{ConnectionProfile, TransportKind};
use term_ui::buttons::{Button, ButtonVariant, segmented_group, segmented_option};
use term_ui::forms::{
    Checkbox, Choice, Combobox, FormField, Input, MultiSelect, NumberActivation, NumberEdit,
    NumberHover, NumberInput, PasswordInput, Select, TextInput, form_error, form_hint,
    form_preview, form_row, settings_fieldset,
};
use term_ui::layout::{LayoutExt, h_stack, v_stack};
use term_ui::modal::WindowHandleRegistry;
use term_ui::modal::{Dialog, dialog_window_bounds, dialog_window_options};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::shell::{WindowResizeHandles, apply_shadow_margins, window_root_with_inset};
use term_ui::theme::{Theme, to_hsla};

use crate::shell::EXPLORER_PROPS_WINDOW_KEY;
use crate::shell::WINDOW_SHADOW_INSET;
use crate::shell::panel::explorer_v::ExplorerView;

/// Total width of the new-connection window, including the client-side
/// shadow inset (the reference design is 580px wide).
const PROPS_WINDOW_WIDTH: f32 = 580.0;
/// Total height of the new-connection window, including the shadow inset.
const PROPS_WINDOW_HEIGHT: f32 = 600.0;
/// Minimum width the new-connection window can be resized to.
const PROPS_WINDOW_MIN_WIDTH: f32 = 460.0;
/// Minimum height the new-connection window can be resized to.
const PROPS_WINDOW_MIN_HEIGHT: f32 = 400.0;
/// Port column width in host/port and proxy host/port rows.
const PORT_COLUMN_WIDTH: f32 = 120.0;
/// Baud-rate field width (number input with stepper).
const BAUD_FIELD_WIDTH: f32 = 120.0;
/// Default proxy port for SOCKS5 / HTTP CONNECT credentials.
const DEFAULT_PROXY_PORT: u16 = 1080;
/// Maximum number of SSH jump hops the form accepts.
const MAX_JUMP_HOPS: usize = 8;

/// Build the native window options for the new-connection window:
/// centered on the parent window bounds (or the primary display when
/// the parent bounds are unknown), as a modal dialog like About.
pub(in crate::shell) fn with_explorer_props_options(
    parent_bounds: Option<Bounds<Pixels>>,
    cx: &App,
) -> WindowOptions {
    let bounds = dialog_window_bounds(
        parent_bounds,
        PROPS_WINDOW_WIDTH,
        PROPS_WINDOW_HEIGHT,
        cx,
    );
    dialog_window_options(
        i18n("dialog.explorer_props.title"),
        bounds,
        size(px(PROPS_WINDOW_MIN_WIDTH), px(PROPS_WINDOW_MIN_HEIGHT)),
        "termx",
    )
}

/// SSH authentication choices, in menu order. Persisted with the
/// profile; the value strings round-trip through the select menu
/// and the draft/model layers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum AuthMethod {
    /// Agent keys, then a key file, then a password.
    #[default]
    Auto,
    Agent,
    Password,
    PrivateKey,
    KeyboardInteractive,
    /// Kerberos ticket via GSSAPI (single sign-on).
    Gssapi,
}

impl AuthMethod {
    const ALL: [Self; 6] = [
        Self::Auto,
        Self::Agent,
        Self::Password,
        Self::PrivateKey,
        Self::KeyboardInteractive,
        Self::Gssapi,
    ];

    fn value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Agent => "agent",
            Self::Password => "password",
            Self::PrivateKey => "private-key",
            Self::KeyboardInteractive => "keyboard-interactive",
            Self::Gssapi => "gssapi",
        }
    }

    fn from_value(value: &str) -> Self {
        match value {
            "agent" => Self::Agent,
            "password" => Self::Password,
            "private-key" => Self::PrivateKey,
            "keyboard-interactive" => Self::KeyboardInteractive,
            "gssapi" => Self::Gssapi,
            _ => Self::Auto,
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Auto => "dialog.explorer_props.auth_auto",
            Self::Agent => "dialog.explorer_props.auth_agent",
            Self::Password => "dialog.explorer_props.auth_password",
            Self::PrivateKey => "dialog.explorer_props.auth_private_key",
            Self::KeyboardInteractive => "dialog.explorer_props.auth_keyboard",
            Self::Gssapi => "dialog.explorer_props.auth_gssapi",
        }
    }

    fn detail_key(self) -> &'static str {
        match self {
            Self::Auto => "dialog.explorer_props.auth_auto_detail",
            Self::Agent => "dialog.explorer_props.auth_agent_detail",
            Self::Password => "dialog.explorer_props.auth_password_detail",
            Self::PrivateKey => "dialog.explorer_props.auth_private_key_detail",
            Self::KeyboardInteractive => "dialog.explorer_props.auth_keyboard_detail",
            Self::Gssapi => "dialog.explorer_props.auth_gssapi_detail",
        }
    }

    fn hint_key(self) -> &'static str {
        match self {
            Self::Auto => "dialog.explorer_props.auth_hint_auto",
            Self::Agent => "dialog.explorer_props.auth_hint_agent",
            Self::Password => "dialog.explorer_props.auth_hint_password",
            Self::PrivateKey => "dialog.explorer_props.auth_hint_private_key",
            Self::KeyboardInteractive => "dialog.explorer_props.auth_hint_keyboard",
            Self::Gssapi => "dialog.explorer_props.auth_hint_gssapi",
        }
    }
}

/// Proxy presentation choices, persisted with the profile. Only
/// `JumpHost` is applied to SSH connections today.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ProxyKind {
    /// Connect directly.
    #[default]
    None,
    Socks5,
    HttpConnect,
    /// Use the globally configured proxy.
    Global,
    /// Chain through SSH jump hosts (SSH transport only).
    JumpHost,
}

impl ProxyKind {
    /// Segment order for the SSH proxy segmented control.
    const ALL: [Self; 5] = [
        Self::None,
        Self::Global,
        Self::Socks5,
        Self::HttpConnect,
        Self::JumpHost,
    ];

    /// Segmented order for Telnet / TCP (no jump hosts there).
    const SEGMENTED: [Self; 4] = [Self::None, Self::Global, Self::Socks5, Self::HttpConnect];

    /// Short label used by the proxy segmented control.
    fn segmented_label_key(self) -> &'static str {
        match self {
            Self::None => "dialog.explorer_props.proxy_none",
            Self::Global => "dialog.explorer_props.proxy_global",
            Self::Socks5 => "dialog.explorer_props.proxy_socks5",
            Self::HttpConnect => "dialog.explorer_props.proxy_http",
            Self::JumpHost => "dialog.explorer_props.proxy_jump",
        }
    }

    fn needs_credentials(self) -> bool {
        matches!(self, Self::Socks5 | Self::HttpConnect)
    }

    /// Stable string form used by the draft/model layers.
    fn value(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Global => "global",
            Self::Socks5 => "socks5",
            Self::HttpConnect => "http-connect",
            Self::JumpHost => "jump-host",
        }
    }

    /// Parse the draft string; unknown values mean `None`.
    fn from_value(value: &str) -> Self {
        match value {
            "global" => Self::Global,
            "socks5" => Self::Socks5,
            "http-connect" => Self::HttpConnect,
            "jump-host" => Self::JumpHost,
            _ => Self::None,
        }
    }
}

/// Serial segmented fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SerialKind {
    DataBits,
    Parity,
    StopBits,
    FlowControl,
}

/// Numeric fields with spinner steppers, and the range each clamps to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepKind {
    Port,
    Baud,
    ProxyPort,
    JumpPort,
}

impl StepKind {
    fn range(self) -> (i64, i64) {
        match self {
            Self::Baud => (1, 4_000_000),
            _ => (1, 65_535),
        }
    }
}

/// Boolean checkbox rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CheckKind {
    LocalEcho,
    SftpEnabled,
    ProxyRemember,
}

/// TERM choices offered by the editable combo, after the default entry.
const TERM_CHOICES: [&str; 8] = [
    "xterm-256color",
    "xterm-kitty",
    "xterm-ghostty",
    "screen-256color",
    "tmux-256color",
    "xterm",
    "linux",
    "vt100",
];

/// Transport tab order of the reference design.
const TAB_ORDER: [TransportKind; 5] = [
    TransportKind::Ssh,
    TransportKind::Telnet,
    TransportKind::Tcp,
    TransportKind::Serial,
    TransportKind::Tty,
];

/// One SSH jump hop as held by the form, persisted with the profile.
/// Hops added from an Explorer SSH profile mirror it and are not
/// editable.
#[derive(Clone, Debug)]
struct JumpHop {
    host: String,
    port: u16,
    username: String,
    auth: AuthMethod,
    private_key: String,
    password: String,
    from_profile: bool,
    profile_id: Option<String>,
}

impl JumpHop {
    /// One-line summary: `user@host:port · auth label`, bracketing
    /// IPv6-style hosts.
    fn label(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        format!(
            "{}@{}:{} · {}",
            self.username,
            host,
            self.port,
            i18n(self.auth.label_key())
        )
    }
}

/// View backing the new-connection dialog window. Every editor is an
/// entity owned here so GPUI keeps focus, selection and IME state;
/// popup open/highlight state lives inside the term-ui select-family
/// components themselves. Values are read back only when saving.
pub struct ExplorerPropsView {
    /// Explorer that persists the new profile on save.
    explorer: Entity<ExplorerView>,
    focus_handle: FocusHandle,
    /// Currently selected transport tab (SSH in the reference design).
    transport: TransportKind,
    /// Folder preselected for the new profile (from a folder's
    /// "New session" context-menu item); `None` is the top level.
    folder_id: Option<String>,
    /// Profile being edited (Properties mode); `None` is a new
    /// connection. Edit mode locks the transport (no tabs shown)
    /// and saves back to this profile instead of adding one.
    editing_id: Option<String>,
    /// Localized validation message from the last failed save.
    error: Option<String>,
    /// Authentication choice (persisted with the profile).
    auth: AuthMethod,
    /// Proxy choice (persisted with the profile).
    proxy_kind: ProxyKind,
    /// Serial choices, as the raw draft strings the model validates.
    data_bits: String,
    parity: String,
    stop_bits: String,
    flow_control: String,
    /// Local-echo toggle (persisted).
    local_echo: bool,
    /// SFTP-file-browser toggle, default on (persisted).
    sftp_enabled: bool,
    /// "Remember proxy password" toggle: gates persisting the proxy password.
    proxy_remember: bool,
    /// Whether the last proxy test found the proxy host empty.
    proxy_host_error: bool,
    /// Proxy test result message (the test itself is a stub).
    proxy_test_message: String,
    /// Serial devices found by the last discovery scan.
    serial_devices: Vec<String>,
    /// Serial discovery result message, shown under the scan button.
    serial_scan_message: String,
    /// Jump hops in connect order (persisted with the profile).
    hops: Vec<JumpHop>,
    /// Whether the inline custom-hop form is shown.
    jump_form_open: bool,
    /// Hop index being edited in the custom form, if any.
    jump_editing: Option<usize>,
    /// Authentication choice of the custom-hop form.
    jump_auth: AuthMethod,
    /// Whether the last jump-host edit was rejected.
    jump_error: bool,
    name: Entity<TextInput>,
    host: Entity<TextInput>,
    port: Entity<TextInput>,
    username: Entity<TextInput>,
    shell: Entity<TextInput>,
    term: Entity<TextInput>,
    cwd: Entity<TextInput>,
    baud_rate: Entity<TextInput>,
    private_key: Entity<TextInput>,
    password: Entity<TextInput>,
    /// Telnet login password (persisted with the profile).
    telnet_password: Entity<TextInput>,
    /// Raw TCP login password (persisted with the profile).
    tcp_password: Entity<TextInput>,
    /// Serial console login password (persisted with the profile).
    serial_password: Entity<TextInput>,
    proxy_host: Entity<TextInput>,
    proxy_port: Entity<TextInput>,
    proxy_username: Entity<TextInput>,
    proxy_password: Entity<TextInput>,
    jump_user: Entity<TextInput>,
    jump_host: Entity<TextInput>,
    jump_private_key: Entity<TextInput>,
    jump_port: Entity<TextInput>,
    jump_password: Entity<TextInput>,
    /// Hover state shared by the `term-ui` number fields.
    number_hover: NumberHover,
}

impl ExplorerPropsView {
    /// New dialog with a preselected folder for the saved profile.
    pub fn with_folder(
        explorer: Entity<ExplorerView>,
        folder_id: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let local = ConnectionDraft::blank(TransportKind::Tty);
        let user = default_username();
        let view = Self {
            explorer,
            focus_handle: cx.focus_handle(),
            transport: TransportKind::Ssh,
            folder_id,
            editing_id: None,
            error: None,
            auth: AuthMethod::Auto,
            proxy_kind: ProxyKind::None,
            data_bits: "8".to_owned(),
            parity: "none".to_owned(),
            stop_bits: "1".to_owned(),
            flow_control: "none".to_owned(),
            local_echo: false,
            sftp_enabled: true,
            proxy_remember: false,
            proxy_host_error: false,
            proxy_test_message: String::new(),
            serial_devices: Vec::new(),
            serial_scan_message: String::new(),
            hops: Vec::new(),
            jump_form_open: false,
            jump_editing: None,
            jump_auth: AuthMethod::Auto,
            jump_error: false,
            number_hover: None,
            name: new_editor(cx, false, false),
            host: new_editor(cx, false, false),
            port: new_editor(cx, true, false),
            username: new_editor(cx, false, false),
            shell: new_editor(cx, false, false),
            term: new_editor(cx, false, false),
            cwd: new_editor(cx, false, false),
            baud_rate: new_editor(cx, true, false),
            private_key: new_editor(cx, false, false),
            password: new_editor(cx, false, true),
            telnet_password: new_editor(cx, false, true),
            tcp_password: new_editor(cx, false, true),
            serial_password: new_editor(cx, false, true),
            proxy_host: new_editor(cx, false, false),
            proxy_port: new_editor(cx, true, false),
            proxy_username: new_editor(cx, false, false),
            proxy_password: new_editor(cx, false, true),
            jump_user: new_editor(cx, false, false),
            jump_host: new_editor(cx, false, false),
            jump_private_key: new_editor(cx, false, false),
            jump_port: new_editor(cx, true, false),
            jump_password: new_editor(cx, false, true),
        };
        set_input(
            &view.name,
            i18n("dialog.explorer_props.default_label"),
            cx,
        );
        set_input(&view.port, "22", cx);
        set_input(&view.username, &user, cx);
        set_input(&view.cwd, &local.cwd, cx);
        set_input(&view.baud_rate, "115200", cx);
        set_input(&view.proxy_port, &DEFAULT_PROXY_PORT.to_string(), cx);
        set_input(&view.jump_port, "22", cx);
        set_input(&view.jump_user, &user, cx);
        view
    }

    /// Properties dialog for an existing profile: the same form
    /// prefilled from the profile, with the transport locked.
    /// Saving updates the profile in place (see `save`); the
    /// authentication, password, key, proxy and jump state is
    /// prefilled from the saved profile too.
    pub fn with_profile(
        explorer: Entity<ExplorerView>,
        profile: ConnectionProfile,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = ConnectionDraft::from_profile(&profile);
        let mut view = Self::with_folder(explorer, draft.folder_id.clone(), cx);
        view.editing_id = Some(profile.id.clone());
        view.transport = draft.transport;
        set_input(&view.name, &draft.name, cx);
        // Serial profiles keep the device in `serial.device`; every
        // other transport uses the host editor for the endpoint.
        let host = if draft.transport == TransportKind::Serial {
            &draft.device
        } else {
            &draft.host
        };
        set_input(&view.host, host, cx);
        let port = if draft.port.is_empty() {
            default_port(draft.transport).to_string()
        } else {
            draft.port.clone()
        };
        set_input(&view.port, &port, cx);
        if !draft.username.is_empty() {
            set_input(&view.username, &draft.username, cx);
        }
        set_input(&view.shell, &draft.shell, cx);
        set_input(&view.term, &draft.term, cx);
        set_input(&view.cwd, &draft.cwd, cx);
        set_input(&view.baud_rate, &draft.baud_rate, cx);
        view.data_bits = draft.data_bits.clone();
        view.parity = draft.parity.clone();
        view.stop_bits = draft.stop_bits.clone();
        view.flow_control = draft.flow_control.clone();
        view.auth = AuthMethod::from_value(&draft.auth_method);
        view.proxy_kind = ProxyKind::from_value(&draft.proxy_kind);
        view.local_echo = draft.local_echo;
        view.sftp_enabled = draft.sftp_enabled;
        view.proxy_remember = draft.proxy_remember;
        view.hops = draft
            .jump_hosts
            .iter()
            .map(|hop| JumpHop {
                host: hop.host.clone(),
                port: hop
                    .port
                    .parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .unwrap_or(22),
                username: hop.username.clone(),
                auth: AuthMethod::from_value(&hop.auth_method),
                private_key: hop.private_key.clone(),
                password: hop.password.clone(),
                from_profile: hop.profile_id.is_some(),
                profile_id: hop.profile_id.clone(),
            })
            .collect();
        set_input(&view.private_key, &draft.private_key, cx);
        match draft.transport {
            TransportKind::Ssh => set_input(&view.password, &draft.password, cx),
            TransportKind::Telnet => {
                set_input(&view.telnet_password, &draft.password, cx)
            }
            TransportKind::Tcp => set_input(&view.tcp_password, &draft.password, cx),
            TransportKind::Serial => {
                set_input(&view.serial_password, &draft.password, cx)
            }
            TransportKind::Tty => {}
        }
        set_input(&view.proxy_host, &draft.proxy_host, cx);
        if !draft.proxy_port.is_empty() {
            set_input(&view.proxy_port, &draft.proxy_port, cx);
        }
        set_input(&view.proxy_username, &draft.proxy_username, cx);
        set_input(&view.proxy_password, &draft.proxy_password, cx);
        view
    }

    /// Switch the transport tab. The label, remote host/device, shell
    /// text, username and TERM text are kept (shell is a separate
    /// editor from the remote host); SSH resets the port to 22 and
    /// Telnet to 23, other transports keep the current port. Leaving
    /// SSH clears SSH-only state (jump hops, jump proxy choice).
    fn select_transport(&mut self, kind: TransportKind, cx: &mut Context<Self>) {
        if self.transport == kind {
            return;
        }
        self.transport = kind;
        self.error = None;
        self.jump_error = false;
        if kind != TransportKind::Ssh {
            self.hops.clear();
            self.jump_form_open = false;
            self.jump_editing = None;
            set_input(&self.jump_password, "", cx);
            if self.proxy_kind == ProxyKind::JumpHost {
                self.proxy_kind = ProxyKind::None;
            }
        }
        match kind {
            TransportKind::Ssh => set_input(&self.port, "22", cx),
            TransportKind::Telnet => set_input(&self.port, "23", cx),
            _ => {}
        }
        cx.notify();
    }

    fn set_serial(&mut self, kind: SerialKind, value: String, cx: &mut Context<Self>) {
        match kind {
            SerialKind::DataBits => self.data_bits = value,
            SerialKind::Parity => self.parity = value,
            SerialKind::StopBits => self.stop_bits = value,
            SerialKind::FlowControl => self.flow_control = value,
        }
        cx.notify();
    }

    fn toggle_check(&mut self, kind: CheckKind, cx: &mut Context<Self>) {
        match kind {
            CheckKind::LocalEcho => self.local_echo = !self.local_echo,
            CheckKind::SftpEnabled => self.sftp_enabled = !self.sftp_enabled,
            CheckKind::ProxyRemember => self.proxy_remember = !self.proxy_remember,
        }
        cx.notify();
    }

    /// Step a numeric editor by `delta`, clamped to its range; an
    /// empty or invalid field steps from its default. Baud steps by
    /// 1200; the rest by 1 (the term-ui stepper multiplies by 10 with
    /// Shift, which the clamping absorbs at the ends).
    fn step_field(&mut self, kind: StepKind, delta: i32, cx: &mut Context<Self>) {
        let (editor, default) = match kind {
            StepKind::Port => (&self.port, i64::from(default_port(self.transport))),
            StepKind::Baud => (&self.baud_rate, 115_200),
            StepKind::ProxyPort => (&self.proxy_port, i64::from(DEFAULT_PROXY_PORT)),
            StepKind::JumpPort => (&self.jump_port, 22),
        };
        let (min, max) = kind.range();
        let current = input_value(editor, cx)
            .parse::<i64>()
            .ok()
            .filter(|value| *value > 0)
            .unwrap_or(default);
        let step = match kind {
            StepKind::Baud => i64::from(delta) * 1200,
            _ => i64::from(delta),
        };
        let next = (current + step).clamp(min, max);
        set_input(editor, &next.to_string(), cx);
        cx.notify();
    }

    /// Discover serial devices synchronously (the `/dev` scan is
    /// small); an empty result is reported as a hint.
    fn scan_serial(&mut self, cx: &mut Context<Self>) {
        self.serial_devices = discovered_serial_devices();
        self.serial_scan_message = if self.serial_devices.is_empty() {
            i18n("dialog.explorer_props.serial_no_devices").to_owned()
        } else {
            String::new()
        };
        cx.notify();
    }

    /// Proxy test stub: no connection is attempted on this branch;
    /// an empty custom-proxy host is still reported.
    fn test_proxy(&mut self, cx: &mut Context<Self>) {
        self.proxy_host_error = self.proxy_kind.needs_credentials()
            && input_value(&self.proxy_host, cx).is_empty();
        if self.proxy_host_error {
            self.proxy_test_message.clear();
        }
        cx.notify();
    }

    /// Reconcile the profile-backed jump hops with the multi-select's
    /// chosen profile ids: removed profiles drop out, newly chosen
    /// ones append in connect order (custom hops are untouched), and
    /// choosing past the hop cap flags the jump error.
    fn reconcile_jump_profiles(&mut self, selected: &[SharedString], cx: &mut Context<Self>) {
        let profiles: Vec<ConnectionProfile> = self
            .explorer
            .read(cx)
            .profiles()
            .iter()
            .filter(|profile| profile.transport == TransportKind::Ssh)
            .cloned()
            .collect();
        self.hops.retain(|hop| {
            !hop.from_profile
                || hop
                    .profile_id
                    .as_deref()
                    .is_some_and(|id| selected.iter().any(|value| &*value == id))
        });
        let mut rejected = false;
        for value in selected {
            let id: &str = value;
            if self
                .hops
                .iter()
                .any(|hop| hop.profile_id.as_deref() == Some(id))
            {
                continue;
            }
            let Some(profile) = profiles.iter().find(|profile| profile.id == id) else {
                continue;
            };
            if self.hops.len() >= MAX_JUMP_HOPS {
                rejected = true;
                continue;
            }
            self.hops.push(JumpHop {
                host: profile.host.clone(),
                port: if profile.port == 0 { 22 } else { profile.port },
                username: profile.username.clone(),
                auth: AuthMethod::Auto,
                private_key: profile
                    .private_key
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                password: profile.password.clone(),
                from_profile: true,
                profile_id: Some(profile.id.clone()),
            });
        }
        self.jump_error = rejected;
        cx.notify();
    }

    /// Start editing a custom hop in the inline form.
    fn edit_jump_host(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(hop) = self.hops.get(index).cloned() else {
            return;
        };
        set_input(&self.jump_user, &hop.username, cx);
        set_input(&self.jump_host, &hop.host, cx);
        set_input(&self.jump_port, &hop.port.to_string(), cx);
        set_input(&self.jump_password, &hop.password, cx);
        set_input(&self.jump_private_key, &hop.private_key, cx);
        self.jump_auth = hop.auth;
        self.jump_editing = Some(index);
        self.jump_form_open = true;
        self.jump_error = false;
        cx.notify();
    }

    /// Reset the custom-hop form to a blank add form.
    fn reset_jump_form(&mut self, cx: &mut App) {
        set_input(&self.jump_user, &default_username(), cx);
        set_input(&self.jump_host, "", cx);
        set_input(&self.jump_port, "22", cx);
        set_input(&self.jump_password, "", cx);
        set_input(&self.jump_private_key, "", cx);
        self.jump_editing = None;
        self.jump_form_open = false;
        self.jump_auth = AuthMethod::Auto;
        self.jump_error = false;
    }

    /// Add (or save, when editing) the custom hop from the form.
    fn submit_jump_host(&mut self, cx: &mut Context<Self>) {
        let host = input_value(&self.jump_host, cx);
        if host.is_empty() {
            self.jump_error = true;
            cx.notify();
            return;
        }
        let hop = JumpHop {
            host,
            port: input_value(&self.jump_port, cx)
                .parse::<u16>()
                .ok()
                .filter(|port| *port != 0)
                .unwrap_or(22),
            username: input_value(&self.jump_user, cx),
            auth: self.jump_auth,
            private_key: input_value(&self.jump_private_key, cx),
            password: input_value(&self.jump_password, cx),
            from_profile: false,
            profile_id: None,
        };
        if let Some(index) = self.jump_editing {
            if let Some(slot) = self.hops.get_mut(index) {
                *slot = hop;
            }
        } else if self.hops.len() < MAX_JUMP_HOPS {
            self.hops.push(hop);
        } else {
            self.jump_error = true;
            cx.notify();
            return;
        }
        self.reset_jump_form(cx);
        cx.notify();
    }

    fn remove_jump_host(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.hops.len() {
            self.hops.remove(index);
        }
        if self.jump_editing == Some(index) {
            self.reset_jump_form(cx);
        }
        cx.notify();
    }

    /// Read the current editors and selections into a draft. All
    /// form state — authentication, passwords, private key, proxy,
    /// jumps, echo and SFTP toggles — is carried into the profile
    /// and persisted (the proxy password only when its "remember"
    /// toggle is set; that gating happens in `into_profile`).
    fn draft(&self, cx: &App) -> ConnectionDraft {
        let host = input_value(&self.host, cx);
        let shell_text = input_value(&self.shell, cx);
        let shell = if shell_text.is_empty() {
            ConnectionDraft::blank(TransportKind::Tty).shell
        } else {
            shell_text
        };
        // One password editor per transport; only the selected
        // transport's editor is shown, so read exactly that one.
        let password = match self.transport {
            TransportKind::Ssh => input_value(&self.password, cx),
            TransportKind::Telnet => input_value(&self.telnet_password, cx),
            TransportKind::Tcp => input_value(&self.tcp_password, cx),
            TransportKind::Serial => input_value(&self.serial_password, cx),
            TransportKind::Tty => String::new(),
        };
        ConnectionDraft {
            transport: self.transport,
            name: input_value(&self.name, cx),
            host: host.clone(),
            port: input_value(&self.port, cx),
            // Shown on every non-Local form (SSH auth row, and the
            // Telnet/TCP/Serial login rows); Local profiles ignore it.
            username: if matches!(
                self.transport,
                TransportKind::Ssh | TransportKind::Telnet | TransportKind::Tcp | TransportKind::Serial
            ) {
                input_value(&self.username, cx)
            } else {
                String::new()
            },
            shell,
            cwd: input_value(&self.cwd, cx),
            device: host,
            baud_rate: input_value(&self.baud_rate, cx),
            data_bits: self.data_bits.clone(),
            parity: self.parity.clone(),
            stop_bits: self.stop_bits.clone(),
            flow_control: self.flow_control.clone(),
            term: input_value(&self.term, cx),
            folder_id: self.folder_id.clone(),
            auth_method: self.auth.value().to_owned(),
            password,
            private_key: input_value(&self.private_key, cx),
            proxy_kind: self.proxy_kind.value().to_owned(),
            proxy_host: input_value(&self.proxy_host, cx),
            proxy_port: input_value(&self.proxy_port, cx),
            proxy_username: input_value(&self.proxy_username, cx),
            proxy_password: input_value(&self.proxy_password, cx),
            proxy_remember: self.proxy_remember,
            jump_hosts: self
                .hops
                .iter()
                .map(|hop| JumpHostDraft {
                    host: hop.host.clone(),
                    port: hop.port.to_string(),
                    username: hop.username.clone(),
                    auth_method: hop.auth.value().to_owned(),
                    private_key: hop.private_key.clone(),
                    password: hop.password.clone(),
                    profile_id: hop.profile_id.clone(),
                })
                .collect(),
            local_echo: self.local_echo,
            sftp_enabled: self.sftp_enabled,
        }
    }

    /// Validate the dialog-level rules, then persist via the
    /// explorer. Returns `true` when the profile was added (the
    /// caller then closes the window).
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        if input_value(&self.name, cx).is_empty() {
            self.error = Some(i18n("dialog.explorer_props.name_empty").to_owned());
            cx.notify();
            return false;
        }
        if self.transport == TransportKind::Ssh
            && self.proxy_kind == ProxyKind::JumpHost
            && self.hops.is_empty()
        {
            self.jump_error = true;
            self.error = Some(i18n("dialog.explorer_props.jump_invalid").to_owned());
            cx.notify();
            return false;
        }
        let draft = self.draft(cx);
        let editing_id = self.editing_id.clone();
        let result = match editing_id {
            // Properties: update in place; no new terminal opens.
            Some(id) => self
                .explorer
                .update(cx, move |view, view_cx| view.update_profile(id, draft, view_cx)),
            None => self
                .explorer
                .update(cx, move |view, view_cx| view.add_profile(draft, view_cx)),
        };
        match result {
            Ok(_) => true,
            Err(error) => {
                self.error = Some(explorer_error_message(error));
                cx.notify();
                false
            }
        }
    }

    /// The full form body between the dialog title bar and footer.
    /// The `Dialog` shell hosts this in its scroll region, so fields
    /// below the fold scroll.
    ///
    /// Each transport has its own form function (`ssh_form`,
    /// `telnet_form`, `tcp_form`, `serial_form`, `local_form`) with
    /// its own field set — SSH picks an authentication method,
    /// Telnet/TCP/Serial log in with username + password — rather
    /// than one shared
    /// layout driven by conditionals. Only the transport tabs, the
    /// validation error line and generic field primitives are shared.
    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut body = v_stack().w_full().gap(px(16.0));
        // Properties edits keep the profile's transport, so only
        // the new-connection dialog shows the transport tabs.
        if self.editing_id.is_none() {
            body = body.child(self.transport_tabs(cx));
        }
        body = body.child(match self.transport {
            TransportKind::Ssh => self.ssh_form(window, cx),
            TransportKind::Telnet => self.telnet_form(window, cx),
            TransportKind::Tcp => self.tcp_form(window, cx),
            TransportKind::Serial => self.serial_form(window, cx),
            TransportKind::Tty => self.local_form(cx),
        });
        if let Some(error) = self.error.as_ref() {
            body = body.child(form_error(error.clone(), cx));
        }
        body
    }

    /// Session label field (every form starts with it).
    fn label_field(&self) -> FormField {
        self.text_field(
            "explorer-props-name",
            i18n("dialog.explorer_props.label"),
            &self.name,
            "",
        )
    }

    /// Folder select closing every form: top level plus the user
    /// folders from the explorer model.
    fn folder_field(&self, cx: &mut Context<Self>) -> FormField {
        let mut choices = vec![Choice::new("", i18n("dialog.explorer_props.top_level"))];
        for folder in self.explorer.read(cx).folders() {
            choices.push(Choice::new(folder.id.clone(), folder.name.clone()));
        }
        FormField::new(i18n("dialog.explorer_props.folder")).child(
            Select::new("explorer-props-folder", choices)
                .selected(self.folder_id.as_deref().unwrap_or(""))
                .placeholder(i18n("dialog.explorer_props.top_level"))
                .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                    this.folder_id = (!value.is_empty()).then(|| value.to_string());
                    cx.notify();
                })),
        )
    }

    /// Per-transport preview hint closing every form.
    fn preview_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        form_preview(cx).child(form_hint(
            i18n(preview_key(self.transport)).to_owned(),
            cx,
        ))
    }

    /// SSH form: host/port, TERM, username + authentication (with
    /// the password / private-key detail the method needs), proxy
    /// including jump hosts, then the SFTP toggle.
    fn ssh_form(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(16.0));
        section = section.child(self.label_field());
        section = section.child(self.host_port_row(window, cx));
        section = section.child(self.term_section());
        section = section.child(self.ssh_auth_row(cx));
        if self.auth == AuthMethod::Password {
            section = section.child(self.password_field(
                "explorer-props-password",
                i18n("dialog.explorer_props.password"),
                &self.password,
            ));
        }
        if matches!(self.auth, AuthMethod::Auto | AuthMethod::PrivateKey) {
            section = section.child(self.text_field(
                "explorer-props-private-key",
                i18n("dialog.explorer_props.private_key_file"),
                &self.private_key,
                i18n("dialog.explorer_props.placeholder_private_key"),
            ));
        }
        section = section.child(self.proxy_section(&ProxyKind::ALL, cx));
        if self.proxy_kind == ProxyKind::JumpHost {
            section = section.child(self.jump_section(window, cx));
        }
        if self.proxy_kind.needs_credentials() {
            section = section.child(self.proxy_credentials_section(window, cx));
        }
        if self.proxy_kind == ProxyKind::Global {
            section = section.child(self.proxy_test_section(cx));
        }
        section = section.child(self.checkbox_row(
            CheckKind::SftpEnabled,
            "explorer-props-sftp",
            i18n("dialog.explorer_props.sftp_enabled").to_owned(),
            self.sftp_enabled,
            cx,
        ));
        section = section.child(self.folder_field(cx));
        section = section.child(self.preview_section(cx));
        section
    }

    /// Telnet form: host/port, TERM, username/password login (the
    /// remote prompts for them; no SSH auth methods or key files),
    /// proxy, then local echo.
    fn telnet_form(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(16.0));
        section = section.child(self.label_field());
        section = section.child(self.host_port_row(window, cx));
        section = section.child(self.term_section());
        section = section.child(
            v_stack()
                .w_full()
                .gap(px(4.0))
                .child(
                    form_row()
                        .child(self.username_field().flex_1().min_w_0())
                        .child(
                            self.password_field(
                                "explorer-props-telnet-password",
                                i18n("dialog.explorer_props.password"),
                                &self.telnet_password,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .child(form_hint(
                    i18n("dialog.explorer_props.login_prompt_hint").to_owned(),
                    cx,
                )),
        );
        section = section.child(self.proxy_section(&ProxyKind::SEGMENTED, cx));
        if self.proxy_kind.needs_credentials() {
            section = section.child(self.proxy_credentials_section(window, cx));
        }
        if self.proxy_kind == ProxyKind::Global {
            section = section.child(self.proxy_test_section(cx));
        }
        section = section.child(self.checkbox_row(
            CheckKind::LocalEcho,
            "explorer-props-local-echo",
            i18n("dialog.explorer_props.local_echo").to_owned(),
            self.local_echo,
            cx,
        ));
        section = section.child(self.folder_field(cx));
        section = section.child(self.preview_section(cx));
        section
    }

    /// Raw TCP form: host/port, username/password login (for
    /// services that prompt for them; no SSH auth methods), proxy,
    /// then local echo. No TERM field.
    fn tcp_form(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(16.0));
        section = section.child(self.label_field());
        section = section.child(self.host_port_row(window, cx));
        section = section.child(
            v_stack()
                .w_full()
                .gap(px(4.0))
                .child(
                    form_row()
                        .child(self.username_field().flex_1().min_w_0())
                        .child(
                            self.password_field(
                                "explorer-props-tcp-password",
                                i18n("dialog.explorer_props.password"),
                                &self.tcp_password,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .child(form_hint(
                    i18n("dialog.explorer_props.login_prompt_hint").to_owned(),
                    cx,
                )),
        );
        section = section.child(self.proxy_section(&ProxyKind::SEGMENTED, cx));
        if self.proxy_kind.needs_credentials() {
            section = section.child(self.proxy_credentials_section(window, cx));
        }
        if self.proxy_kind == ProxyKind::Global {
            section = section.child(self.proxy_test_section(cx));
        }
        section = section.child(self.checkbox_row(
            CheckKind::LocalEcho,
            "explorer-props-local-echo",
            i18n("dialog.explorer_props.local_echo").to_owned(),
            self.local_echo,
            cx,
        ));
        section = section.child(self.folder_field(cx));
        section = section.child(self.preview_section(cx));
        section
    }

    /// Serial form: device + discovery, baud rate and the line
    /// settings, username/password console login, then local echo.
    /// No TERM or proxy fields.
    fn serial_form(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(16.0));
        section = section.child(self.label_field());
        section = section.child(self.device_field());
        section = section.child(self.serial_discover_section(cx));
        section = section.child(self.number_field(
            "explorer-props-baud-rate",
            i18n("dialog.explorer_props.baud_rate"),
            &self.baud_rate,
            StepKind::Baud,
            BAUD_FIELD_WIDTH,
            window,
            cx,
        ));
        section = section.child(self.serial_segmented(
            "explorer-props-data-bits",
            i18n("dialog.explorer_props.data_bits"),
            SerialKind::DataBits,
            &self.data_bits,
            &[
                ("5".to_owned(), "5".to_owned()),
                ("6".to_owned(), "6".to_owned()),
                ("7".to_owned(), "7".to_owned()),
                ("8".to_owned(), "8".to_owned()),
            ],
            cx,
        ));
        section = section.child(self.serial_segmented(
            "explorer-props-parity",
            i18n("dialog.explorer_props.parity"),
            SerialKind::Parity,
            &self.parity,
            &[
                (
                    "none".to_owned(),
                    i18n("dialog.explorer_props.parity_none").to_owned(),
                ),
                (
                    "odd".to_owned(),
                    i18n("dialog.explorer_props.parity_odd").to_owned(),
                ),
                (
                    "even".to_owned(),
                    i18n("dialog.explorer_props.parity_even").to_owned(),
                ),
            ],
            cx,
        ));
        section = section.child(self.serial_segmented(
            "explorer-props-stop-bits",
            i18n("dialog.explorer_props.stop_bits"),
            SerialKind::StopBits,
            &self.stop_bits,
            &[("1".to_owned(), "1".to_owned()), ("2".to_owned(), "2".to_owned())],
            cx,
        ));
        section = section.child(self.serial_segmented(
            "explorer-props-flow-control",
            i18n("dialog.explorer_props.flow_control"),
            SerialKind::FlowControl,
            &self.flow_control,
            &[
                (
                    "none".to_owned(),
                    i18n("dialog.explorer_props.flow_none").to_owned(),
                ),
                (
                    "software".to_owned(),
                    i18n("dialog.explorer_props.flow_software").to_owned(),
                ),
                (
                    "hardware".to_owned(),
                    i18n("dialog.explorer_props.flow_hardware").to_owned(),
                ),
            ],
            cx,
        ));
        section = section.child(
            v_stack()
                .w_full()
                .gap(px(4.0))
                .child(
                    form_row()
                        .child(self.username_field().flex_1().min_w_0())
                        .child(
                            self.password_field(
                                "explorer-props-serial-password",
                                i18n("dialog.explorer_props.password"),
                                &self.serial_password,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .child(form_hint(
                    i18n("dialog.explorer_props.login_prompt_hint").to_owned(),
                    cx,
                )),
        );
        section = section.child(self.checkbox_row(
            CheckKind::LocalEcho,
            "explorer-props-local-echo",
            i18n("dialog.explorer_props.local_echo").to_owned(),
            self.local_echo,
            cx,
        ));
        section = section.child(self.folder_field(cx));
        section = section.child(self.preview_section(cx));
        section
    }

    /// Local form: shell combo with its hint, then TERM.
    fn local_form(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(16.0));
        section = section.child(self.label_field());
        section = section.child(self.shell_field(cx));
        section = section.child(self.term_section());
        section = section.child(self.folder_field(cx));
        section = section.child(self.preview_section(cx));
        section
    }

    /// Segmented transport tabs across the top of the form.
    fn transport_tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let options: Vec<AnyElement> = TAB_ORDER
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                let kind = *kind;
                segmented_option(
                    ("explorer-props-transport", index),
                    self.transport == kind,
                    true,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_transport(kind, cx);
                }))
                .child(transport_tab_label(kind))
                .into_any_element()
            })
            .collect();
        segmented_group(cx).children(options)
    }

    /// Host + port row for the SSH, Telnet and TCP forms.
    fn host_port_row(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        form_row()
            .child(
                self.text_field(
                    "explorer-props-host",
                    i18n("dialog.explorer_props.host"),
                    &self.host,
                    i18n("dialog.explorer_props.placeholder_host"),
                )
                .flex_1()
                .min_w_0(),
            )
            .child(
                self.number_field(
                    "explorer-props-port",
                    i18n("dialog.explorer_props.port"),
                    &self.port,
                    StepKind::Port,
                    PORT_COLUMN_WIDTH,
                    window,
                    cx,
                )
                .w(px(PORT_COLUMN_WIDTH))
                .flex_shrink_0(),
            )
    }

    /// Shell editable combo with its hint (Local form only).
    fn shell_field(&self, cx: &mut Context<Self>) -> gpui::Div {
        v_stack()
            .w_full()
            .gap(px(4.0))
            .child(
                FormField::new(i18n("dialog.explorer_props.shell"))
                    .child(
                        Combobox::new("explorer-props-shell", &self.shell, shell_choices())
                            .placeholder(i18n("dialog.explorer_props.shell_default")),
                    )
                    .flex_1()
                    .min_w_0(),
            )
            .child(form_hint(
                i18n("dialog.explorer_props.shell_hint").to_owned(),
                cx,
            ))
    }

    /// Serial device text field (Serial form only).
    fn device_field(&self) -> FormField {
        self.text_field(
            "explorer-props-host",
            i18n("dialog.explorer_props.device"),
            &self.host,
            i18n("dialog.explorer_props.placeholder_device"),
        )
        .flex_1()
        .min_w_0()
    }

    /// TERM editable combo section (Local, SSH and Telnet only).
    fn term_section(&self) -> FormField {
        FormField::new(i18n("dialog.explorer_props.term"))
            .hint(i18n("dialog.explorer_props.term_hint"))
            .child(
                Combobox::new("explorer-props-term", &self.term, term_choices())
                    .placeholder(i18n("dialog.explorer_props.term_default")),
            )
    }

    /// "Discover serial devices" button, scan message and the device
    /// choices from the last scan (clicking one fills the device field).
    fn serial_discover_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(4.0));
        section = section.child(
            h_stack().w_full().child(
                Button::new("explorer-props-scan-serial", ButtonVariant::Secondary)
                    .child(i18n("dialog.explorer_props.serial_discover").to_owned())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.scan_serial(cx);
                    })),
            ),
        );
        if !self.serial_scan_message.is_empty() {
            section = section.child(form_hint(self.serial_scan_message.clone(), cx));
        }
        let current = input_value(&self.host, cx);
        let chunks: Vec<Vec<AnyElement>> = self
            .serial_devices
            .iter()
            .enumerate()
            .map(|(index, device)| (index, device.clone()))
            .collect::<Vec<_>>()
            .chunks(4)
            .map(|chunk| {
                chunk
                    .iter()
                    .map(|(index, device)| {
                        let clicked = device.clone();
                        segmented_option(
                            ("explorer-props-device", *index),
                            current == *device,
                            true,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            set_input(&this.host, &clicked, cx);
                            cx.notify();
                        }))
                        .child(device.clone())
                        .into_any_element()
                    })
                    .collect()
            })
            .collect();
        for chunk in chunks {
            section = section.child(segmented_group(cx).children(chunk));
        }
        section
    }

    /// One serial choice row as a labelled segmented control.
    fn serial_segmented(
        &self,
        id: &'static str,
        label: &str,
        kind: SerialKind,
        current: &str,
        options: &[(String, String)],
        cx: &mut Context<Self>,
    ) -> FormField {
        let segments: Vec<AnyElement> = options
            .iter()
            .enumerate()
            .map(|(index, (value, option_label))| {
                let value = value.clone();
                segmented_option((id, index), value == current, true, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_serial(kind, value.clone(), cx);
                    }))
                    .child(option_label.clone())
                    .into_any_element()
            })
            .collect();
        FormField::new(label).child(segmented_group(cx).children(segments))
    }

    /// Username half of a login row (SSH forms own their username
    /// inside `ssh_auth_row`; Telnet/TCP/Serial pair it with a
    /// password field).
    fn username_field(&self) -> FormField {
        self.text_field(
            "explorer-props-username",
            i18n("dialog.explorer_props.username"),
            &self.username,
            "",
        )
    }

    /// SSH username + Authentication select row, with the hint for
    /// the selected method under the select column.
    fn ssh_auth_row(&self, cx: &mut Context<Self>) -> gpui::Div {
        form_row()
            .child(
                self.text_field(
                    "explorer-props-username",
                    i18n("dialog.explorer_props.username"),
                    &self.username,
                    "",
                )
                .flex_1()
                .min_w_0(),
            )
            .child(
                FormField::new(i18n("dialog.explorer_props.authentication"))
                    .hint(i18n(self.auth.hint_key()))
                    .child(
                        Select::new("explorer-props-auth", auth_choices())
                            .selected(self.auth.value())
                            .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                                this.auth = AuthMethod::from_value(value);
                                this.error = None;
                                cx.notify();
                            })),
                    )
                    .flex_1()
                    .min_w_0(),
            )
    }

    /// Proxy segmented control with its per-kind hint. The calling
    /// form supplies the segment set: SSH passes `ProxyKind::ALL`
    /// (with JumpHost), Telnet/TCP pass `ProxyKind::SEGMENTED`.
    fn proxy_section(&self, kinds: &[ProxyKind], cx: &mut Context<Self>) -> FormField {
        let segments: Vec<AnyElement> = kinds
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                let kind = *kind;
                segmented_option(
                    ("explorer-props-proxy-kind", index),
                    self.proxy_kind == kind,
                    true,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.proxy_kind = kind;
                    this.error = None;
                    cx.notify();
                }))
                .child(i18n(kind.segmented_label_key()).to_owned())
                .into_any_element()
            })
            .collect();
        FormField::new(i18n("dialog.explorer_props.proxy"))
            .hint(i18n(proxy_hint_key(self.proxy_kind)))
            .child(segmented_group(cx).children(segments))
    }

    /// SOCKS5 / HTTP CONNECT credential fields: host+port row,
    /// optional username/password row, remember toggle and the
    /// test-proxy stub button.
    fn proxy_credentials_section(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(16.0));
        section = section.child(
            form_row()
                .child(
                    self.text_field(
                        "explorer-props-proxy-host",
                        i18n("dialog.explorer_props.proxy_host"),
                        &self.proxy_host,
                        "",
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    self.number_field(
                        "explorer-props-proxy-port",
                        i18n("dialog.explorer_props.proxy_port"),
                        &self.proxy_port,
                        StepKind::ProxyPort,
                        PORT_COLUMN_WIDTH,
                        window,
                        cx,
                    )
                    .w(px(PORT_COLUMN_WIDTH))
                    .flex_shrink_0(),
                ),
        );
        if self.proxy_host_error {
            section = section.child(form_error(
                i18n("dialog.explorer_props.proxy_host_empty"),
                cx,
            ));
        }
        section = section.child(
            form_row()
                .child(
                    self.text_field(
                        "explorer-props-proxy-username",
                        i18n("dialog.explorer_props.proxy_username_optional"),
                        &self.proxy_username,
                        "",
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    self.password_field(
                        "explorer-props-proxy-password",
                        i18n("dialog.explorer_props.proxy_password_optional"),
                        &self.proxy_password,
                    )
                    .flex_1()
                    .min_w_0(),
                ),
        );
        section = section.child(self.checkbox_row(
            CheckKind::ProxyRemember,
            "explorer-props-proxy-remember",
            i18n("dialog.explorer_props.proxy_remember").to_owned(),
            self.proxy_remember,
            cx,
        ));
        section = section.child(self.proxy_test_button(cx));
        section
    }

    /// "Test proxy" stub button row (plus its message, when any).
    fn proxy_test_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        v_stack()
            .w_full()
            .gap(px(4.0))
            .child(self.proxy_test_button(cx))
    }

    fn proxy_test_button(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut section = v_stack().w_full().gap(px(4.0));
        section = section.child(
            h_stack().w_full().child(
                Button::new("explorer-props-proxy-test", ButtonVariant::Secondary)
                    .child(i18n("dialog.explorer_props.proxy_test").to_owned())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.test_proxy(cx);
                    })),
            ),
        );
        if !self.proxy_test_message.is_empty() {
            section = section.child(form_hint(self.proxy_test_message.clone(), cx));
        }
        section
    }

    /// SSH jump-host section: profile multi-select + custom-hop form
    /// toggle, hint, and the grouped hop list.
    fn jump_section(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let profiles: Vec<ConnectionProfile> = self
            .explorer
            .read(cx)
            .profiles()
            .iter()
            .filter(|profile| profile.transport == TransportKind::Ssh)
            .cloned()
            .collect();
        let choices: Vec<Choice> = profiles
            .iter()
            .map(|profile| {
                Choice::new(
                    profile.id.clone(),
                    format!(
                        "{} · {}@{}:{}",
                        profile.name,
                        profile.username,
                        profile.host,
                        if profile.port == 0 { 22 } else { profile.port }
                    ),
                )
            })
            .collect();
        let selected_ids: Vec<String> = self
            .hops
            .iter()
            .filter_map(|hop| hop.profile_id.clone())
            .collect();
        let placeholder = if profiles.is_empty() {
            i18n("dialog.explorer_props.jump_select_none")
        } else {
            i18n("dialog.explorer_props.jump_select")
        };
        let mut section = v_stack().w_full().gap(px(12.0));
        section = section.child(
            h_stack()
                .w_full()
                .gap(px(10.0))
                .items_end()
                .child(
                    FormField::new(i18n("dialog.explorer_props.jump_add_label"))
                        .child(
                            MultiSelect::new("explorer-props-jump-profile", choices)
                                .selected(selected_ids)
                                .placeholder(placeholder)
                                .on_change(cx.listener(
                                    |this, values: &[SharedString], _, cx| {
                                        this.reconcile_jump_profiles(values, cx);
                                    },
                                )),
                        )
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    Button::new("explorer-props-jump-custom", ButtonVariant::Secondary)
                        .child(i18n("dialog.explorer_props.jump_custom").to_owned())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.jump_form_open = !this.jump_form_open;
                            if !this.jump_form_open {
                                this.jump_editing = None;
                            }
                            cx.notify();
                        })),
                ),
        );
        section = section.child(form_hint(
            i18n("dialog.explorer_props.jump_hint").to_owned(),
            cx,
        ));
        if self.jump_form_open {
            section = section.child(self.jump_custom_form(window, cx));
        }
        let hops_body = if self.hops.is_empty() {
            form_hint(i18n("dialog.explorer_props.jump_none"), cx).into_any_element()
        } else {
            let rows: Vec<AnyElement> = self
                .hops
                .iter()
                .enumerate()
                .map(|(index, hop)| self.jump_hop_row(index, hop, cx))
                .collect();
            v_stack()
                .w_full()
                .gap(px(6.0))
                .children(rows)
                .into_any_element()
        };
        section = section.child(settings_fieldset(
            i18n("dialog.explorer_props.jump_hosts_title"),
            hops_body,
            cx,
        ));
        if self.jump_error {
            section = section.child(form_error(
                i18n("dialog.explorer_props.jump_invalid"),
                cx,
            ));
        }
        section
    }

    /// Inline custom-hop form: username/port row, host, authentication
    /// (with its conditional password/private-key fields), then
    /// Cancel / Add (or Save while editing).
    fn jump_custom_form(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut form = v_stack().w_full().gap(px(12.0));
        form = form.child(
            form_row()
                .child(
                    self.text_field(
                        "explorer-props-jump-user",
                        i18n("dialog.explorer_props.username"),
                        &self.jump_user,
                        "",
                    )
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    self.number_field(
                        "explorer-props-jump-port",
                        i18n("dialog.explorer_props.port"),
                        &self.jump_port,
                        StepKind::JumpPort,
                        PORT_COLUMN_WIDTH,
                        window,
                        cx,
                    )
                    .w(px(PORT_COLUMN_WIDTH))
                    .flex_shrink_0(),
                ),
        );
        form = form.child(self.text_field(
            "explorer-props-jump-host",
            i18n("dialog.explorer_props.host"),
            &self.jump_host,
            "",
        ));
        form = form.child(
            FormField::new(i18n("dialog.explorer_props.authentication"))
                .hint(i18n(self.jump_auth.hint_key()))
                .child(
                    Select::new("explorer-props-jump-auth", auth_choices())
                        .selected(self.jump_auth.value())
                        .on_change(cx.listener(|this, value: &SharedString, _, cx| {
                            this.jump_auth = AuthMethod::from_value(value);
                            cx.notify();
                        })),
                ),
        );
        if self.jump_auth == AuthMethod::Password {
            form = form.child(self.password_field(
                "explorer-props-jump-password",
                i18n("dialog.explorer_props.password"),
                &self.jump_password,
            ));
        }
        if matches!(self.jump_auth, AuthMethod::Auto | AuthMethod::PrivateKey) {
            form = form.child(self.text_field(
                "explorer-props-jump-private-key",
                i18n("dialog.explorer_props.private_key_file"),
                &self.jump_private_key,
                i18n("dialog.explorer_props.placeholder_private_key"),
            ));
        }
        let editing = self.jump_editing.is_some();
        form = form.child(
            h_stack()
                .w_full()
                .gap(px(8.0))
                .child(
                    Button::new("explorer-props-jump-cancel", ButtonVariant::Secondary)
                        .child(i18n("dialog.explorer_props.cancel").to_owned())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reset_jump_form(cx);
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("explorer-props-jump-add", ButtonVariant::Primary)
                        .child(
                            i18n(if editing {
                                "dialog.explorer_props.save"
                            } else {
                                "dialog.explorer_props.add"
                            })
                            .to_owned(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_jump_host(cx);
                        })),
                ),
        );
        form
    }

    /// One jump-hop row: index, summary, edit (custom hops only) and
    /// remove actions.
    fn jump_hop_row(
        &self,
        index: usize,
        hop: &JumpHop,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let ui = Theme::get(cx).ui;
        let mut row = div()
            .id(("explorer-props-jump-row", index))
            .h(px(28.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .bg(to_hsla(ui.control_bg))
            .border_1()
            .border_color(to_hsla(ui.control_line))
            .child(
                div()
                    .w(px(18.0))
                    .flex_shrink_0()
                    .ui_text(12.0, ui.muted)
                    .child((index + 1).to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ellipsis_line()
                    .ui_text(12.0, ui.ink)
                    .child(hop.label()),
            );
        if !hop.from_profile {
            row = row.child(
                Button::new(
                    ("explorer-props-jump-edit", index),
                    ButtonVariant::Ghost,
                )
                .prefix(tinted_icon(IconName::Rename, 12.0, to_hsla(ui.muted)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_jump_host(index, cx);
                })),
            );
        }
        row.child(
            Button::new(
                ("explorer-props-jump-remove", index),
                ButtonVariant::Ghost,
            )
            .prefix(tinted_icon(IconName::Close, 12.0, to_hsla(ui.muted)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.remove_jump_host(index, cx);
            })),
        )
        .into_any_element()
    }

    /// Label + single-line input field.
    fn text_field(
        &self,
        id: &'static str,
        label: &str,
        editor: &Entity<TextInput>,
        placeholder: &str,
    ) -> FormField {
        FormField::new(label).child(Input::new(id, editor).placeholder(placeholder).w_full())
    }

    /// Labelled numeric field from `term-ui`: the right-aligned editor
    /// value with its stepper rail, stepping through `step_field`.
    /// The rail disables at the range ends.
    fn number_field(
        &self,
        id: &'static str,
        label: &str,
        editor: &Entity<TextInput>,
        kind: StepKind,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FormField {
        let (min, max) = kind.range();
        let current = input_value(editor, cx).parse::<i64>().unwrap_or(0);
        FormField::new(label).child(
            NumberInput {
                id,
                width,
                height: term_ui::forms::COMPACT_FORM_HEIGHT,
                unit: None,
                at_min: current <= min,
                at_max: current >= max,
                focused: editor.read(cx).focus_handle(cx).is_focused(window),
                dark: false,
                activation: NumberActivation::Press,
            }
            .render_entity(
                editor,
                self.number_hover,
                number_hover_state,
                move |view, edit, view_cx| {
                    if let NumberEdit::Step(delta) = edit {
                        view.step_field(kind, delta, view_cx);
                    }
                },
                &cx.entity(),
                window,
                cx,
            ),
        )
    }

    /// Masked password field with reveal toggle.
    fn password_field(
        &self,
        id: &'static str,
        label: &str,
        editor: &Entity<TextInput>,
    ) -> FormField {
        FormField::new(label).child(PasswordInput::new(
            Input::new(id, editor).w_full(),
            (id, 2_000usize),
        ))
    }

    /// Checkbox row from term-ui's `Checkbox`: the mark, its label,
    /// and anywhere on the row toggles.
    fn checkbox_row(
        &self,
        kind: CheckKind,
        id: &'static str,
        label: String,
        checked: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        Checkbox::new(id, checked)
            .label(label)
            .draw(cx)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_check(kind, cx);
            }))
    }
}

impl Render for ExplorerPropsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Theme::get(cx).ui;
        let (left, right, top, bottom) = apply_shadow_margins(window, WINDOW_SHADOW_INSET);

        let save_host = cx.weak_entity();
        let editing = self.editing_id.is_some();
        let title = if editing {
            i18n("dialog.explorer_props.properties_title")
        } else {
            i18n("dialog.explorer_props.title")
        };
        let dialog = Dialog::window(
            "dialog-explorer-props",
            i18n("dialog.explorer_props.category"),
            title,
        )
        .custom_chrome(true)
        .escape_closes(true)
        .focus(self.focus_handle.clone())
        .on_close(|window, cx| {
            WindowHandleRegistry::unregister_window(cx, EXPLORER_PROPS_WINDOW_KEY);
            window.remove_window();
        })
        .children([self.body(window, cx)])
        .action(
            Button::new("explorer-props-cancel", ButtonVariant::Secondary)
                .child(i18n("dialog.explorer_props.cancel").to_owned())
                .on_click(|_, window, cx| {
                    WindowHandleRegistry::unregister_window(cx, EXPLORER_PROPS_WINDOW_KEY);
                    window.remove_window()
                }),
        )
        .action({
            let save_label = if editing {
                i18n("dialog.explorer_props.save").to_owned()
            } else {
                i18n("dialog.explorer_props.save_connect").to_owned()
            };
            let mut save_button =
                Button::new("explorer-props-save", ButtonVariant::Primary).child(save_label);
            if !editing {
                save_button = save_button.suffix(tinted_icon(
                    IconName::ArrowRight,
                    14.0,
                    to_hsla(ui.primary_button_ink),
                ));
            }
            save_button.on_click(move |_, window, app| {
                let saved = save_host
                    .update(app, |this, cx| this.save(cx))
                    .unwrap_or(false);
                if saved {
                    WindowHandleRegistry::unregister_window(app, EXPLORER_PROPS_WINDOW_KEY);
                    window.remove_window();
                }
            })
        });

        window_root_with_inset(dialog, left, right, top, bottom, &ui)
            .child(WindowResizeHandles {
                thin_left: false,
                thin_right: false,
                shadow_inset: WINDOW_SHADOW_INSET,
            })
    }
}

/// `NumberInput` hover-state accessor for this view.
fn number_hover_state(view: &mut ExplorerPropsView) -> &mut NumberHover {
    &mut view.number_hover
}

fn new_editor(
    cx: &mut Context<ExplorerPropsView>,
    digits: bool,
    masked: bool,
) -> Entity<TextInput> {
    cx.new(move |cx| {
        let mut editor = TextInput::new(cx);
        if digits {
            editor = editor.digits().align_right();
        }
        if masked {
            editor = editor.masked();
        }
        editor
    })
}

fn set_input(input: &Entity<TextInput>, value: &str, cx: &mut App) {
    let value = value.to_owned();
    input.update(cx, move |editor, cx| {
        editor.set_text(&value, cx);
    });
}

fn input_value(input: &Entity<TextInput>, cx: &App) -> String {
    input.read(cx).text().trim().to_owned()
}

/// Current OS user name, used as the default username.
fn default_username() -> String {
    match std::env::var("USER") {
        Ok(user) if !user.trim().is_empty() => user,
        _ => std::env::var("USERNAME").unwrap_or_default(),
    }
}

/// Transport tab label: the localized "Local" (uppercased like the
/// reference design), otherwise the transport's uppercase badge.
fn transport_tab_label(kind: TransportKind) -> String {
    match kind {
        TransportKind::Tty => i18n("terminal.location.local").to_uppercase(),
        kind => kind.badge().to_owned(),
    }
}

/// Authentication select choices (value, label, detail note) in menu order.
fn auth_choices() -> Vec<Choice> {
    AuthMethod::ALL
        .iter()
        .map(|method| {
            Choice::new(method.value(), i18n(method.label_key()))
                .note(i18n(method.detail_key()))
        })
        .collect()
}

/// Hint key for a proxy kind.
fn proxy_hint_key(kind: ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Global => "dialog.explorer_props.proxy_global_hint",
        ProxyKind::JumpHost => "dialog.explorer_props.proxy_jump_hint",
        _ => "dialog.explorer_props.proxy_password_hint",
    }
}

/// TERM combo choices: the default entry (empty value) first, then the
/// common terminal types.
fn term_choices() -> Vec<Choice> {
    let mut choices = vec![Choice::new(
        "",
        i18n("dialog.explorer_props.term_default"),
    )];
    choices.extend(
        TERM_CHOICES
            .iter()
            .map(|term| Choice::new(*term, *term)),
    );
    choices
}

/// Shell combo choices: the default entry (empty value) first, then
/// the installed shells found on this system.
fn shell_choices() -> Vec<Choice> {
    let mut choices = vec![Choice::new(
        "",
        i18n("dialog.explorer_props.shell_default"),
    )];
    choices.extend(
        discovered_shells()
            .into_iter()
            .map(|path| Choice::new(path.clone(), path)),
    );
    choices
}

/// Installed shell executables on Unix: the `/etc/shells` entries
/// plus the usual candidates resolved through `PATH`, existing files
/// only, sorted and deduplicated. On Windows, `cmd.exe` /
/// `powershell.exe` resolved through `PATH`.
fn discovered_shells() -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    #[cfg(not(windows))]
    {
        if let Ok(text) = std::fs::read_to_string("/etc/shells") {
            candidates.extend(
                text.lines()
                    .map(str::trim)
                    .filter(|line| line.starts_with('/'))
                    .map(str::to_owned),
            );
        }
        if let Some(paths) = std::env::var_os("PATH") {
            for name in ["bash", "sh", "dash", "zsh", "fish", "tmux"] {
                if let Some(path) = std::env::split_paths(&paths)
                    .map(|dir| dir.join(name))
                    .find(|path| path.is_file())
                {
                    candidates.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(paths) = std::env::var_os("PATH") {
            for name in ["cmd.exe", "powershell.exe"] {
                if let Some(path) = std::env::split_paths(&paths)
                    .map(|dir| dir.join(name))
                    .find(|path| path.is_file())
                {
                    candidates.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }
    candidates.retain(|path| std::path::Path::new(path).is_file());
    candidates.sort();
    candidates.dedup();
    candidates
}

/// Serial device paths visible under `/dev` on Unix (USB/ACM serial
/// adapters and macOS `cu.*` devices). Other platforms report none,
/// leaving manual path entry.
#[allow(unused_mut)]
fn discovered_serial_devices() -> Vec<String> {
    let mut devices: Vec<String> = Vec::new();
    #[cfg(unix)]
    if let Ok(entries) = std::fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("ttyUSB")
                || name.starts_with("ttyACM")
                || name.starts_with("cu.")
            {
                devices.push(format!("/dev/{name}"));
            }
        }
    }
    devices.sort();
    devices.dedup();
    devices
}

/// Per-transport preview hint key.
fn preview_key(kind: TransportKind) -> &'static str {
    match kind {
        TransportKind::Tty => "dialog.explorer_props.preview_local",
        TransportKind::Ssh => "dialog.explorer_props.preview_ssh",
        TransportKind::Serial => "dialog.explorer_props.preview_serial",
        TransportKind::Tcp => "dialog.explorer_props.preview_tcp",
        TransportKind::Telnet => "dialog.explorer_props.preview_telnet",
    }
}

fn explorer_error_message(error: ExplorerError) -> String {
    let key = match error {
        ExplorerError::InvalidPort => "explorer.error.invalid_port",
        ExplorerError::InvalidSerial => "explorer.error.invalid_serial",
        ExplorerError::InvalidShell => "explorer.error.invalid_shell",
        ExplorerError::RequiredHost => "explorer.error.required_host",
        ExplorerError::RequiredDevice => "explorer.error.required_device",
        ExplorerError::InvalidBaudRate => "explorer.error.invalid_baud",
        ExplorerError::NotFound => "explorer.error.not_found",
    };
    i18n(key).to_owned()
}
