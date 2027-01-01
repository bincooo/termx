use std::path::PathBuf;

use term_persist::{FormData, Store};
use term_terminal::{
    ConnectionProfile, SerialDataBits, SerialFlowControl, SerialParity, SerialSettings,
    SerialStopBits, TransportKind,
};

/// The form collection key used for the saved connection list.
pub const CONNECTIONS_FORM_ID: &str = "shell.explorer.connections";
/// The key inside that form containing the JSON array of profiles.
pub const CONNECTIONS_KEY: &str = "connections";

/// Validation failures are kept UI-independent. The application maps these
/// variants to localized messages when it renders the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExplorerError {
    InvalidPort,
    InvalidSerial,
    InvalidShell,
    RequiredHost,
    RequiredDevice,
    InvalidBaudRate,
}

/// Raw connection form values. Editors remain in the UI layer; this structure
/// is the boundary between those editors and the connection model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionDraft {
    pub transport: TransportKind,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub shell: String,
    pub cwd: String,
    pub device: String,
    pub baud_rate: String,
    pub data_bits: String,
    pub parity: String,
    pub stop_bits: String,
    pub flow_control: String,
}

impl ConnectionDraft {
    /// Convert a saved profile into the values displayed by the form.
    pub fn from_profile(profile: &ConnectionProfile) -> Self {
        let port = (profile.port != 0)
            .then(|| profile.port.to_string())
            .unwrap_or_default();
        let cwd = profile
            .initial_cwd
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default();
        let data_bits = match profile.serial.data_bits {
            SerialDataBits::Five => "5",
            SerialDataBits::Six => "6",
            SerialDataBits::Seven => "7",
            SerialDataBits::Eight => "8",
        };
        let parity = match profile.serial.parity {
            SerialParity::None => "none",
            SerialParity::Odd => "odd",
            SerialParity::Even => "even",
        };
        let stop_bits = match profile.serial.stop_bits {
            SerialStopBits::One => "1",
            SerialStopBits::Two => "2",
        };
        let flow_control = match profile.serial.flow_control {
            SerialFlowControl::None => "none",
            SerialFlowControl::Software => "software",
            SerialFlowControl::Hardware => "hardware",
        };

        Self {
            transport: profile.transport,
            name: profile.name.clone(),
            host: profile.host.clone(),
            port,
            username: profile.username.clone(),
            shell: profile.shell.clone().unwrap_or_default(),
            cwd,
            device: profile.serial.device.clone(),
            baud_rate: profile.serial.baud_rate.to_string(),
            data_bits: data_bits.to_owned(),
            parity: parity.to_owned(),
            stop_bits: stop_bits.to_owned(),
            flow_control: flow_control.to_owned(),
        }
    }

    /// Build a blank draft with transport-specific defaults.
    pub fn blank(kind: TransportKind) -> Self {
        Self::from_profile(&blank_profile(kind))
    }

    /// Validate and convert raw form values into a credential-free profile.
    pub fn into_profile(self) -> Result<ConnectionProfile, ExplorerError> {
        let kind = self.transport;
        let mut profile = blank_profile(kind);
        profile.name = self.name.trim().to_owned();

        match kind {
            TransportKind::Tty => {
                profile.shell = Some(required(&self.shell, ExplorerError::InvalidShell)?);
                let cwd = self.cwd.trim().to_owned();
                profile.initial_cwd = (!cwd.is_empty()).then(|| PathBuf::from(cwd));
            }
            TransportKind::Ssh => {
                profile.host = required(&self.host, ExplorerError::RequiredHost)?;
                profile.port = parse_port(&self.port, 22)?;
                profile.username = self.username.trim().to_owned();
            }
            TransportKind::Tcp | TransportKind::Telnet => {
                profile.host = required(&self.host, ExplorerError::RequiredHost)?;
                profile.port = parse_port(&self.port, default_port(kind))?;
                if profile.port == 0 {
                    return Err(ExplorerError::InvalidPort);
                }
            }
            TransportKind::Serial => {
                profile.serial.device = required(&self.device, ExplorerError::RequiredDevice)?;
                profile.serial.baud_rate = self
                    .baud_rate
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|rate| *rate != 0)
                    .ok_or(ExplorerError::InvalidBaudRate)?;
                profile.serial.data_bits = match self.data_bits.trim() {
                    "5" => SerialDataBits::Five,
                    "6" => SerialDataBits::Six,
                    "7" => SerialDataBits::Seven,
                    "8" => SerialDataBits::Eight,
                    _ => return Err(ExplorerError::InvalidSerial),
                };
                let parity = self.parity.trim().to_ascii_lowercase();
                profile.serial.parity = match parity.as_str() {
                    "none" => SerialParity::None,
                    "odd" => SerialParity::Odd,
                    "even" => SerialParity::Even,
                    _ => return Err(ExplorerError::InvalidSerial),
                };
                profile.serial.stop_bits = match self.stop_bits.trim() {
                    "1" => SerialStopBits::One,
                    "2" => SerialStopBits::Two,
                    _ => return Err(ExplorerError::InvalidSerial),
                };
                let flow_control = self.flow_control.trim().to_ascii_lowercase();
                profile.serial.flow_control = match flow_control.as_str() {
                    "none" => SerialFlowControl::None,
                    "software" => SerialFlowControl::Software,
                    "hardware" => SerialFlowControl::Hardware,
                    _ => return Err(ExplorerError::InvalidSerial),
                };
            }
        }

        if profile.name.is_empty() {
            let endpoint = profile.endpoint();
            profile.name = if endpoint.is_empty() {
                kind.label().to_owned()
            } else {
                endpoint
            };
        }
        Ok(profile)
    }
}

/// Default port used by the transport-specific form.
pub fn default_port(kind: TransportKind) -> u16 {
    match kind {
        TransportKind::Ssh => 22,
        // Raw TCP has no universal default. This is an editable, conventional
        // example port; Telnet has its standard port below.
        TransportKind::Tcp => 2000,
        TransportKind::Telnet => 23,
        TransportKind::Tty | TransportKind::Serial => 0,
    }
}

/// Build an empty profile with useful transport-specific defaults.
pub fn blank_profile(kind: TransportKind) -> ConnectionProfile {
    if kind == TransportKind::Tty {
        return ConnectionProfile::local();
    }
    ConnectionProfile {
        id: String::new(),
        name: String::new(),
        transport: kind,
        host: String::new(),
        port: default_port(kind),
        username: String::new(),
        shell: None,
        term: None,
        initial_cwd: None,
        serial: SerialSettings::default(),
    }
}

fn required(value: &str, error: ExplorerError) -> Result<String, ExplorerError> {
    let value = value.trim().to_owned();
    if value.is_empty() {
        Err(error)
    } else {
        Ok(value)
    }
}

fn parse_port(value: &str, default: u16) -> Result<u16, ExplorerError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(default);
    }
    value
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or(ExplorerError::InvalidPort)
}

fn transport_key(kind: TransportKind) -> &'static str {
    match kind {
        TransportKind::Tty => "local",
        TransportKind::Ssh => "ssh",
        TransportKind::Tcp => "tcp",
        TransportKind::Serial => "serial",
        TransportKind::Telnet => "telnet",
    }
}

/// Load the JSON array without replacing malformed existing configuration.
fn load_profiles(store: Option<&Store>) -> Vec<ConnectionProfile> {
    let Some(store) = store else {
        return Vec::new();
    };
    let data = match store.load_form(CONNECTIONS_FORM_ID) {
        Ok(data) => data,
        Err(error) => {
            log::warn!("Could not read shell connections: {error}");
            return Vec::new();
        }
    };
    let Some(value) = data.get(CONNECTIONS_KEY) else {
        return Vec::new();
    };
    match serde_json::from_value(value.clone()) {
        Ok(profiles) => profiles,
        Err(error) => {
            log::warn!("Could not decode shell connections: {error}");
            Vec::new()
        }
    }
}

/// Saved connection state and persistence, independent of any UI toolkit.
pub struct ExplorerModel {
    profiles: Vec<ConnectionProfile>,
    selected_id: Option<String>,
    store: Option<Store>,
}

impl ExplorerModel {
    pub fn new(store: Option<Store>) -> Self {
        let profiles = load_profiles(store.as_ref());
        Self {
            profiles,
            selected_id: None,
            store,
        }
    }

    /// Saved profiles in their display order.
    pub fn profiles(&self) -> &[ConnectionProfile] {
        &self.profiles
    }

    pub fn selected_id(&self) -> Option<&str> {
        self.selected_id.as_deref()
    }

    /// Select and return a profile for the UI's open-connection event.
    pub fn select_profile(&mut self, index: usize) -> Option<ConnectionProfile> {
        let profile = self.profiles.get(index).cloned()?;
        self.selected_id = Some(profile.id.clone());
        Some(profile)
    }

    /// Validate, assign an ID, append and persist a connection.
    pub fn add_connection(
        &mut self,
        draft: ConnectionDraft,
    ) -> Result<ConnectionProfile, ExplorerError> {
        let mut profile = draft.into_profile()?;
        let kind = profile.transport;
        profile.id = self.next_profile_id(kind);
        self.selected_id = Some(profile.id.clone());
        self.profiles.push(profile.clone());
        self.persist();
        Ok(profile)
    }

    /// Remove a profile and persist the remaining list.
    pub fn delete_profile(&mut self, index: usize) -> Option<ConnectionProfile> {
        if index >= self.profiles.len() {
            return None;
        }
        let removed = self.profiles.remove(index);
        if self.selected_id.as_deref() == Some(removed.id.as_str()) {
            self.selected_id = None;
        }
        self.persist();
        Some(removed)
    }

    fn next_profile_id(&self, kind: TransportKind) -> String {
        let prefix = transport_key(kind);
        let mut sequence = self.profiles.len() + 1;
        loop {
            let id = format!("conn-{prefix}-{sequence}");
            if !self.profiles.iter().any(|profile| profile.id == id) {
                return id;
            }
            sequence += 1;
        }
    }

    fn persist(&self) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let value = match serde_json::to_value(&self.profiles) {
            Ok(value) => value,
            Err(error) => {
                log::warn!("Could not encode shell connections: {error}");
                return;
            }
        };
        let mut data = FormData::new();
        data.insert(CONNECTIONS_KEY.to_owned(), value);
        if let Err(error) = store.save_form(CONNECTIONS_FORM_ID, &data) {
            log::warn!("Could not save shell connections: {error}");
        }
    }
}

impl Default for ExplorerModel {
    fn default() -> Self {
        Self::new(None)
    }
}
