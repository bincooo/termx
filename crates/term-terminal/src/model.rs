//! Transport-independent connection metadata.
//!
//! A connection profile describes where bytes come from and how to
//! authenticate.  Passwords saved through the Explorer form are stored in
//! the profile (and therefore in the workspace store) by explicit user
//! choice; transports use them only to answer authentication prompts and
//! never log them.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The byte transports understood by the unified terminal view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransportKind {
    /// A local pseudo-terminal (TTY).
    #[default]
    #[serde(alias = "local")]
    Tty,
    Ssh,
    /// Raw TCP.  `raw_tcp` is accepted when reading older profiles.
    #[serde(alias = "raw_tcp", alias = "raw-tcp", alias = "rawtcp")]
    Tcp,
    Serial,
    Telnet,
}

#[allow(non_upper_case_globals)]
impl TransportKind {
    /// Compatibility name used by older TermX profiles.
    pub const Local: Self = Self::Tty;
    /// Compatibility name used by older TermX profiles.
    pub const RawTcp: Self = Self::Tcp;

    pub const ALL: [Self; 5] = [Self::Tty, Self::Ssh, Self::Tcp, Self::Serial, Self::Telnet];

    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Tty => "TTY",
            Self::Ssh => "SSH",
            Self::Tcp => "TCP",
            Self::Serial => "SERIAL",
            Self::Telnet => "TELNET",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tty => "Local terminal",
            Self::Ssh => "SSH",
            Self::Tcp => "Raw TCP",
            Self::Serial => "Serial",
            Self::Telnet => "Telnet",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialDataBits {
    Five,
    Six,
    Seven,
    #[default]
    Eight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialParity {
    #[default]
    None,
    Odd,
    Even,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialStopBits {
    #[default]
    One,
    Two,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SerialFlowControl {
    #[default]
    None,
    Software,
    Hardware,
}

/// Serial settings are kept here so every transport has the same profile
/// shape, even when a particular transport does not use all fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerialSettings {
    pub device: String,
    pub baud_rate: u32,
    pub data_bits: SerialDataBits,
    pub parity: SerialParity,
    pub stop_bits: SerialStopBits,
    pub flow_control: SerialFlowControl,
}

impl Default for SerialSettings {
    fn default() -> Self {
        Self {
            device: String::new(),
            baud_rate: 115_200,
            data_bits: SerialDataBits::Eight,
            parity: SerialParity::None,
            stop_bits: SerialStopBits::One,
            flow_control: SerialFlowControl::None,
        }
    }
}

/// SSH authentication method selected in the Explorer form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SshAuthMethod {
    /// ssh defaults: agent/default keys first, then password prompts.
    #[default]
    Auto,
    /// Public-key authentication via ssh-agent / default key files.
    Agent,
    /// Password (or keyboard-interactive password) authentication.
    Password,
    /// One specific private-key file.
    PrivateKey,
    /// Keyboard-interactive authentication only.
    KeyboardInteractive,
    /// GSSAPI (Kerberos) authentication.
    Gssapi,
}

impl SshAuthMethod {
    /// Stable string form used by the Explorer draft.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Agent => "agent",
            Self::Password => "password",
            Self::PrivateKey => "private-key",
            Self::KeyboardInteractive => "keyboard-interactive",
            Self::Gssapi => "gssapi",
        }
    }

    /// Parse the Explorer draft string; unknown values mean `Auto`.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "agent" => Self::Agent,
            "password" => Self::Password,
            "private-key" => Self::PrivateKey,
            "keyboard-interactive" => Self::KeyboardInteractive,
            "gssapi" => Self::Gssapi,
            _ => Self::Auto,
        }
    }
}

/// Proxy / jump-host choice selected in the Explorer form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProxyKind {
    /// Connect directly.
    #[default]
    None,
    /// Use a globally configured proxy (not yet applied to sessions).
    Global,
    /// SOCKS5 proxy (settings persisted; connection application pending).
    Socks5,
    /// HTTP CONNECT proxy (settings persisted; application pending).
    HttpConnect,
    /// Chain through SSH jump hosts.
    JumpHost,
}

impl ProxyKind {
    /// Stable string form used by the Explorer draft.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Global => "global",
            Self::Socks5 => "socks5",
            Self::HttpConnect => "http-connect",
            Self::JumpHost => "jump-host",
        }
    }

    /// Parse the Explorer draft string; unknown values mean `None`.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "global" => Self::Global,
            "socks5" => Self::Socks5,
            "http-connect" => Self::HttpConnect,
            "jump-host" => Self::JumpHost,
            _ => Self::None,
        }
    }
}

/// Proxy settings from the Explorer form. Credentials were previously
/// view-state only; they now persist with the profile, although SOCKS5 /
/// HTTP proxies are not yet applied to live connections.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySettings {
    #[serde(default)]
    pub kind: ProxyKind,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// Whether `password` is saved at all (Explorer "remember" toggle).
    #[serde(default)]
    pub remember_password: bool,
}

/// One SSH jump hop, in connect order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JumpHostSettings {
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub auth_method: SshAuthMethod,
    #[serde(default)]
    pub private_key: Option<PathBuf>,
    #[serde(default)]
    pub password: String,
    /// Explorer profile this hop was mirrored from at save time, if any.
    #[serde(default)]
    pub profile_id: Option<String>,
}

fn default_true() -> bool {
    true
}

/// A saved or transient connection description.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub transport: TransportKind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub shell: Option<String>,
    pub term: Option<String>,
    pub initial_cwd: Option<PathBuf>,
    pub serial: SerialSettings,
    /// Explorer folder this profile belongs to; `None` (the default
    /// for profiles saved before folders existed) is the top level.
    #[serde(default)]
    pub folder_id: Option<String>,
    /// SSH authentication method (Explorer form).
    #[serde(default)]
    pub auth_method: SshAuthMethod,
    /// Saved login password for SSH / Telnet / TCP / Serial. Empty means
    /// none saved. SSH uses it to answer the first password prompt;
    /// other transports currently only round-trip it through the form.
    #[serde(default)]
    pub password: String,
    /// Private-key file for the `PrivateKey` SSH auth method.
    #[serde(default)]
    pub private_key: Option<PathBuf>,
    /// Proxy / jump-host settings (Explorer form).
    #[serde(default)]
    pub proxy: ProxySettings,
    /// Jump hosts in connect order; used when `proxy.kind` is `JumpHost`.
    #[serde(default)]
    pub jump_hosts: Vec<JumpHostSettings>,
    /// Local-echo toggle (Explorer form).
    #[serde(default)]
    pub local_echo: bool,
    /// SFTP file-browser toggle (Explorer form), default on.
    #[serde(default = "default_true")]
    pub sftp_enabled: bool,
}

impl ConnectionProfile {
    /// Construct the transient local shell profile for ad-hoc TTY tabs.
    #[must_use]
    pub fn local() -> Self {
        #[cfg(not(windows))]
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "/bin/sh".to_owned());
        #[cfg(windows)]
        let shell = std::env::var("COMSPEC")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "cmd.exe".to_owned());

        let name = Path::new(&shell)
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(shell.as_str())
            .to_owned();
        #[cfg(not(windows))]
        let username = std::env::var("USER").unwrap_or_else(|_| "user".to_owned());
        #[cfg(windows)]
        let username = std::env::var("USERNAME").unwrap_or_else(|_| "user".to_owned());
        let initial_cwd = std::env::var_os("HOME").map(PathBuf::from);

        Self {
            id: "conn-local-tty".to_owned(),
            name,
            transport: TransportKind::Tty,
            host: "localhost".to_owned(),
            port: 0,
            username,
            shell: Some(shell),
            term: None,
            initial_cwd,
            serial: SerialSettings::default(),
            folder_id: None,
            auth_method: SshAuthMethod::Auto,
            password: String::new(),
            private_key: None,
            proxy: ProxySettings::default(),
            jump_hosts: Vec::new(),
            local_echo: false,
            sftp_enabled: true,
        }
    }

    /// Effective terminal type sent to the remote/local program.
    #[must_use]
    pub fn term_name(&self) -> &str {
        self.term
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("xterm-256color")
    }

    /// Comma-separated `-J` destination spec for the saved jump hosts,
    /// in connect order. Empty when no hops are saved; callers check
    /// `proxy.kind == ProxyKind::JumpHost` before applying it.
    #[must_use]
    pub fn jump_hosts_spec(&self) -> String {
        self.jump_hosts
            .iter()
            .map(|hop| {
                let port = if hop.port == 0 { 22 } else { hop.port };
                let host = if hop.host.contains(':') && !hop.host.starts_with('[') {
                    format!("[{}]", hop.host)
                } else {
                    hop.host.clone()
                };
                if hop.username.is_empty() {
                    format!("{host}:{port}")
                } else {
                    format!("{}@{host}:{port}", hop.username)
                }
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// A credential-free label suitable for a tab or status bar.
    #[must_use]
    pub fn endpoint(&self) -> String {
        match self.transport {
            TransportKind::Tty => self
                .shell
                .as_deref()
                .and_then(|shell| Path::new(shell).file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("tty")
                .to_owned(),
            TransportKind::Ssh => {
                let endpoint = if self.username.is_empty() {
                    self.host.clone()
                } else {
                    format!("{}@{}", self.username, self.host)
                };
                if self.port == 22 || self.port == 0 {
                    endpoint
                } else {
                    format!("{endpoint}:{}", self.port)
                }
            }
            TransportKind::Tcp | TransportKind::Telnet => format!("{}:{}", self.host, self.port),
            TransportKind::Serial => {
                let device = if self.serial.device.is_empty() {
                    self.host.as_str()
                } else {
                    self.serial.device.as_str()
                };
                format!("{device} @ {}", self.serial.baud_rate)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_transports_have_a_stable_badge() {
        let badges = TransportKind::ALL.map(TransportKind::badge);
        assert_eq!(badges, ["TTY", "SSH", "TCP", "SERIAL", "TELNET"]);
    }

    #[test]
    fn old_profile_names_are_accepted() {
        let local: TransportKind = serde_json::from_str("\"local\"").unwrap();
        let tcp: TransportKind = serde_json::from_str("\"raw_tcp\"").unwrap();
        assert_eq!(local, TransportKind::Tty);
        assert_eq!(tcp, TransportKind::Tcp);
    }
}
