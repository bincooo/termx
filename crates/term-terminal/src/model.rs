//! Transport-independent connection metadata.
//!
//! A connection profile describes where bytes come from.  It deliberately does
//! not contain credentials: authentication is handled by the transport when a
//! session is opened.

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
}

impl ConnectionProfile {
    /// Construct the local shell profile without reading or storing secrets.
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
