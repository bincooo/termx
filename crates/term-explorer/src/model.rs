use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use term_persist::{FormData, Store};
use term_terminal::{
    ConnectionProfile, JumpHostSettings, ProxyKind, ProxySettings, SerialDataBits,
    SerialFlowControl, SerialParity, SerialSettings, SerialStopBits, SshAuthMethod,
    TransportKind,
};

/// The form collection key used for the saved connection list.
pub const CONNECTIONS_FORM_ID: &str = "shell.explorer.connections";
/// The key inside that form containing the JSON array of profiles.
pub const CONNECTIONS_KEY: &str = "connections";
/// The key inside that form containing the favorited profile IDs.
pub const FAVORITES_KEY: &str = "favorite_ids";
/// The key inside that form containing the JSON array of user folders.
pub const FOLDERS_KEY: &str = "folders";

/// A user folder in the explorer tree. Folders nest under Shell
/// sessions (`parent_id` is `None` at the top level); a profile
/// whose `folder_id` points at a folder is listed under that folder
/// instead of its transport group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionFolder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<String>,
}

/// Deepest nesting level for folders (top-level folders are depth 0).
const MAX_FOLDER_DEPTH: usize = 3;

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
    /// The profile being edited no longer exists.
    NotFound,
}

/// Raw jump-host form values, mirroring [`JumpHostSettings`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JumpHostDraft {
    pub host: String,
    pub port: String,
    pub username: String,
    pub auth_method: String,
    pub private_key: String,
    pub password: String,
    pub profile_id: Option<String>,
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
    /// Raw `TERM` value from the form; empty means the default
    /// (`xterm-256color` via [`ConnectionProfile::term_name`]).
    pub term: String,
    /// Folder chosen in the form; `None` is the top level.
    pub folder_id: Option<String>,
    /// SSH authentication method name (`auto`, `agent`, `password`,
    /// `private-key`, `keyboard-interactive`, `gssapi`).
    pub auth_method: String,
    /// Login password for the selected transport (saved verbatim).
    pub password: String,
    /// Private-key file path for the `private-key` auth method.
    pub private_key: String,
    /// Proxy kind name (`none`, `global`, `socks5`, `http-connect`,
    /// `jump-host`).
    pub proxy_kind: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_username: String,
    /// Proxy password; only persisted when `proxy_remember` is set.
    pub proxy_password: String,
    pub proxy_remember: bool,
    /// Jump hosts in connect order.
    pub jump_hosts: Vec<JumpHostDraft>,
    pub local_echo: bool,
    pub sftp_enabled: bool,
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
            term: profile.term.clone().unwrap_or_default(),
            folder_id: profile.folder_id.clone(),
            auth_method: profile.auth_method.as_str().to_owned(),
            password: profile.password.clone(),
            private_key: profile
                .private_key
                .as_ref()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default(),
            proxy_kind: profile.proxy.kind.as_str().to_owned(),
            proxy_host: profile.proxy.host.clone(),
            proxy_port: if profile.proxy.port == 0 {
                String::new()
            } else {
                profile.proxy.port.to_string()
            },
            proxy_username: profile.proxy.username.clone(),
            proxy_password: profile.proxy.password.clone(),
            proxy_remember: profile.proxy.remember_password,
            jump_hosts: profile
                .jump_hosts
                .iter()
                .map(|hop| JumpHostDraft {
                    host: hop.host.clone(),
                    port: if hop.port == 0 {
                        "22".to_owned()
                    } else {
                        hop.port.to_string()
                    },
                    username: hop.username.clone(),
                    auth_method: hop.auth_method.as_str().to_owned(),
                    private_key: hop
                        .private_key
                        .as_ref()
                        .map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    password: hop.password.clone(),
                    profile_id: hop.profile_id.clone(),
                })
                .collect(),
            local_echo: profile.local_echo,
            sftp_enabled: profile.sftp_enabled,
        }
    }

    /// Build a blank draft with transport-specific defaults.
    pub fn blank(kind: TransportKind) -> Self {
        Self::from_profile(&blank_profile(kind))
    }

    /// Validate and convert raw form values into a saved profile,
    /// including the authentication / proxy / jump-host settings.
    pub fn into_profile(self) -> Result<ConnectionProfile, ExplorerError> {
        let kind = self.transport;
        let mut profile = blank_profile(kind);
        profile.name = self.name.trim().to_owned();
        let term = self.term.trim().to_owned();
        profile.term = (!term.is_empty()).then(|| term);
        profile.folder_id = self
            .folder_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);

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
                profile.username = self.username.trim().to_owned();
                if profile.port == 0 {
                    return Err(ExplorerError::InvalidPort);
                }
            }
            TransportKind::Serial => {
                profile.username = self.username.trim().to_owned();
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

        profile.auth_method = SshAuthMethod::from_name(&self.auth_method);
        // Passwords are saved verbatim (no trimming): trailing spaces can
        // be intentional. The proxy password is the exception — it is
        // only stored when the form's "remember" toggle is set.
        profile.password = self.password.clone();
        let private_key = self.private_key.trim().to_owned();
        profile.private_key = (!private_key.is_empty()).then(|| PathBuf::from(private_key));
        profile.proxy.kind = ProxyKind::from_name(&self.proxy_kind);
        profile.proxy.host = self.proxy_host.trim().to_owned();
        profile.proxy.port = parse_port(&self.proxy_port, 1080)?;
        profile.proxy.username = self.proxy_username.trim().to_owned();
        profile.proxy.remember_password = self.proxy_remember;
        profile.proxy.password = if self.proxy_remember {
            self.proxy_password.clone()
        } else {
            String::new()
        };
        profile.jump_hosts = self
            .jump_hosts
            .iter()
            .filter_map(|hop| {
                let host = hop.host.trim().to_owned();
                if host.is_empty() {
                    return None;
                }
                let private_key = hop.private_key.trim().to_owned();
                Some(JumpHostSettings {
                    host,
                    port: hop
                        .port
                        .trim()
                        .parse::<u16>()
                        .ok()
                        .filter(|port| *port != 0)
                        .unwrap_or(22),
                    username: hop.username.trim().to_owned(),
                    auth_method: SshAuthMethod::from_name(&hop.auth_method),
                    private_key: (!private_key.is_empty())
                        .then(|| PathBuf::from(private_key)),
                    password: hop.password.clone(),
                    profile_id: hop
                        .profile_id
                        .clone()
                        .filter(|id| !id.trim().is_empty()),
                })
            })
            .collect();
        profile.local_echo = self.local_echo;
        profile.sftp_enabled = self.sftp_enabled;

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

/// Shell programs seeded on first run, by platform: `(display name, program)`.
fn seed_shells() -> Vec<(&'static str, &'static str)> {
    #[cfg(windows)]
    {
        vec![("cmd", "cmd.exe"), ("powershell", "powershell.exe")]
    }
    #[cfg(not(windows))]
    {
        vec![("bash", "bash"), ("zsh", "zsh"), ("dash", "dash")]
    }
}

fn executable_exists(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.is_file()
            && path
                .metadata()
                .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Whether `program` resolves to an existing executable: directly when it
/// contains a path separator, otherwise by searching `PATH` (plus the
/// standard system directories on Unix, whose GUI launches may carry a
/// minimal `PATH`).
fn shell_available(program: &str) -> bool {
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        return executable_exists(candidate);
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if executable_exists(&dir.join(program)) {
                return true;
            }
        }
    }
    #[cfg(not(windows))]
    for dir in ["/bin", "/usr/bin", "/usr/local/bin"] {
        if executable_exists(&Path::new(dir).join(program)) {
            return true;
        }
    }
    false
}

/// Default local-shell profiles for a fresh install: the platform shells
/// that exist on this system, falling back to the platform's primary
/// shell when none can be found.
fn seeded_profiles() -> Vec<ConnectionProfile> {
    let mut shells: Vec<(&str, &str)> = seed_shells()
        .into_iter()
        .filter(|(_, program)| shell_available(program))
        .collect();
    if shells.is_empty() {
        // No candidate resolved on this system; fall back to the
        // platform's primary shell so Local is never born empty.
        shells = seed_shells().into_iter().take(1).collect();
    }
    shells
        .into_iter()
        .enumerate()
        .map(|(index, (name, program))| {
            let mut profile = blank_profile(TransportKind::Tty);
            profile.id = format!("conn-local-{}", index + 1);
            profile.name = name.to_owned();
            profile.shell = Some(program.to_owned());
            profile
        })
        .collect()
}

/// Load the JSON array without replacing malformed existing configuration.
/// `None` means nothing was ever stored (first run: caller seeds defaults);
/// `Some` is the stored list, which may intentionally be empty.
fn load_profiles(store: Option<&Store>) -> Option<Vec<ConnectionProfile>> {
    let store = store?;
    let data = match store.load_form(CONNECTIONS_FORM_ID) {
        Ok(data) => data,
        Err(error) => {
            log::warn!("Could not read shell connections: {error}");
            return Some(Vec::new());
        }
    };
    let value = data.get(CONNECTIONS_KEY)?;
    match serde_json::from_value(value.clone()) {
        Ok(profiles) => Some(profiles),
        Err(error) => {
            log::warn!("Could not decode shell connections: {error}");
            Some(Vec::new())
        }
    }
}

/// Load favorited profile IDs, keeping only IDs that still exist.
fn load_favorite_ids(
    store: Option<&Store>,
    profiles: &[ConnectionProfile],
) -> Vec<String> {
    let Some(store) = store else {
        return Vec::new();
    };
    let Ok(data) = store.load_form(CONNECTIONS_FORM_ID) else {
        return Vec::new();
    };
    let Some(value) = data.get(FAVORITES_KEY) else {
        return Vec::new();
    };
    let Ok(ids) = serde_json::from_value::<Vec<String>>(value.clone()) else {
        return Vec::new();
    };
    let mut favorites: Vec<String> = Vec::new();
    for id in ids {
        if profiles.iter().any(|profile| profile.id == id)
            && !favorites.contains(&id)
        {
            favorites.push(id);
        }
    }
    favorites
}

/// Load the persisted user folders, dropping duplicate or blank IDs.
fn load_folders(store: Option<&Store>) -> Vec<SessionFolder> {
    let Some(store) = store else {
        return Vec::new();
    };
    let Ok(data) = store.load_form(CONNECTIONS_FORM_ID) else {
        return Vec::new();
    };
    let Some(value) = data.get(FOLDERS_KEY) else {
        return Vec::new();
    };
    let Ok(folders) = serde_json::from_value::<Vec<SessionFolder>>(value.clone()) else {
        return Vec::new();
    };
    let mut out: Vec<SessionFolder> = Vec::new();
    for folder in folders {
        if !folder.id.trim().is_empty() && !out.iter().any(|existing| existing.id == folder.id) {
            out.push(folder);
        }
    }
    out
}

/// Saved connection state and persistence, independent of any UI toolkit.
pub struct ExplorerModel {
    profiles: Vec<ConnectionProfile>,
    selected_id: Option<String>,
    favorite_ids: Vec<String>,
    folders: Vec<SessionFolder>,
    store: Option<Store>,
}

impl ExplorerModel {
    pub fn new(store: Option<Store>) -> Self {
        // First run (nothing stored yet): seed the platform's local shells
        // and persist them right away, so intentionally deleting every
        // profile later stays deleted instead of resurrecting the seeds.
        let stored = load_profiles(store.as_ref());
        let seeded = stored.is_none();
        let mut profiles = stored.unwrap_or_else(seeded_profiles);
        let mut folders = load_folders(store.as_ref());
        {
            let valid_ids: HashSet<String> =
                folders.iter().map(|folder| folder.id.clone()).collect();
            for folder in &mut folders {
                if let Some(parent) = folder.parent_id.clone()
                    && !valid_ids.contains(&parent)
                {
                    folder.parent_id = None;
                }
            }
            // Break parent cycles from malformed stored data.
            let parents: Vec<(String, Option<String>)> = folders
                .iter()
                .map(|folder| (folder.id.clone(), folder.parent_id.clone()))
                .collect();
            let parent_of = |id: &str| {
                parents
                    .iter()
                    .find(|(folder_id, _)| folder_id == id)
                    .and_then(|(_, parent)| parent.clone())
            };
            for index in 0..folders.len() {
                let mut seen: HashSet<String> = HashSet::new();
                let mut current = Some(folders[index].id.clone());
                while let Some(id) = current {
                    if !seen.insert(id.clone()) {
                        folders[index].parent_id = None;
                        break;
                    }
                    current = parent_of(&id);
                }
            }
        }
        // A profile pointing at a folder that no longer exists falls
        // back to the top level (its transport group).
        for profile in &mut profiles {
            if profile
                .folder_id
                .as_deref()
                .is_some_and(|id| !folders.iter().any(|folder| folder.id == id))
            {
                profile.folder_id = None;
            }
        }
        let favorite_ids = load_favorite_ids(store.as_ref(), &profiles);
        let model = Self {
            profiles,
            selected_id: None,
            favorite_ids,
            folders,
            store,
        };
        if seeded {
            model.persist();
        }
        model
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

    /// Toggle a profile's selection: select it when unselected, clear the
    /// selection when it is already selected. Returns the new state
    /// (`Some(true)` selected, `Some(false)` deselected), or `None` when
    /// there is no profile at `index`.
    pub fn toggle_profile(&mut self, index: usize) -> Option<bool> {
        let profile = self.profiles.get(index)?;
        if self.selected_id.as_deref() == Some(profile.id.as_str()) {
            self.selected_id = None;
            Some(false)
        } else {
            self.selected_id = Some(profile.id.clone());
            Some(true)
        }
    }

    /// Whether the profile with `profile_id` is favorited.
    pub fn is_favorite(&self, profile_id: &str) -> bool {
        self.favorite_ids.iter().any(|id| id == profile_id)
    }

    /// Toggle a profile's favorite state and persist it. Returns the new
    /// state (`Some(true)` favorited, `Some(false)` unfavorited), or `None`
    /// when there is no profile at `index`.
    pub fn toggle_favorite(&mut self, index: usize) -> Option<bool> {
        let profile = self.profiles.get(index)?;
        let id = profile.id.clone();
        if let Some(position) = self.favorite_ids.iter().position(|fav| *fav == id) {
            self.favorite_ids.remove(position);
            self.persist();
            Some(false)
        } else {
            self.favorite_ids.push(id);
            self.persist();
            Some(true)
        }
    }

    /// User folders in display order.
    pub fn folders(&self) -> &[SessionFolder] {
        &self.folders
    }

    /// Create a folder under `parent_id` (top level when `None` or
    /// unknown; the name is uniquified among siblings) and persist it.
    pub fn add_folder(&mut self, name: &str, parent_id: Option<&str>) -> SessionFolder {
        let parent_id = parent_id
            .filter(|id| self.folders.iter().any(|folder| folder.id == *id))
            .map(str::to_owned);
        let folder = SessionFolder {
            id: self.next_folder_id(),
            name: self.unique_folder_name(name, parent_id.as_deref()),
            parent_id,
        };
        self.folders.push(folder.clone());
        self.persist();
        folder
    }

    /// Nesting depth of a folder (top level is 0); unknown IDs are 0.
    fn folder_depth(&self, id: &str) -> usize {
        let mut depth = 0;
        let mut current = self
            .folders
            .iter()
            .find(|folder| folder.id == id)
            .and_then(|folder| folder.parent_id.clone());
        let mut seen: HashSet<String> = HashSet::from([id.to_owned()]);
        while let Some(parent) = current {
            if !seen.insert(parent.clone()) {
                break;
            }
            depth += 1;
            current = self
                .folders
                .iter()
                .find(|folder| folder.id == parent)
                .and_then(|folder| folder.parent_id.clone());
        }
        depth
    }

    /// The folder and every folder nested under it.
    pub fn descendant_folder_ids(&self, root: &str) -> HashSet<String> {
        let mut out: HashSet<String> = HashSet::from([root.to_owned()]);
        let mut queue = vec![root.to_owned()];
        while let Some(current) = queue.pop() {
            for folder in &self.folders {
                if folder.parent_id.as_deref() == Some(current.as_str())
                    && out.insert(folder.id.clone())
                {
                    queue.push(folder.id.clone());
                }
            }
        }
        out
    }

    /// Whether folder `source` may be moved under `destination`
    /// without creating a cycle or exceeding the depth cap.
    pub fn can_move_folder_into(&self, source: &str, destination: &str) -> bool {
        if source == destination
            || !self.folders.iter().any(|folder| folder.id == source)
            || !self.folders.iter().any(|folder| folder.id == destination)
        {
            return false;
        }
        let descendants = self.descendant_folder_ids(source);
        if descendants.contains(destination) {
            return false;
        }
        let source_depth = self.folder_depth(source);
        let subtree_height = descendants
            .iter()
            .map(|id| self.folder_depth(id).saturating_sub(source_depth))
            .max()
            .unwrap_or(0);
        self.folder_depth(destination) + 1 + subtree_height <= MAX_FOLDER_DEPTH
    }

    /// Move a folder under `parent_id` (`None` for the top level).
    pub fn move_folder_into(&mut self, source: &str, parent_id: Option<&str>) -> bool {
        if !self.folders.iter().any(|folder| folder.id == source) {
            return false;
        }
        if let Some(parent) = parent_id
            && !self.can_move_folder_into(source, parent)
        {
            return false;
        }
        let folder = self
            .folders
            .iter_mut()
            .find(|folder| folder.id == source)
            .expect("folder existence checked above");
        folder.parent_id = parent_id.map(str::to_owned);
        self.persist();
        true
    }

    /// File a profile into a folder (`None` for the top level).
    pub fn move_profile_into(&mut self, profile_id: &str, folder_id: Option<&str>) -> bool {
        if let Some(folder) = folder_id
            && !self.folders.iter().any(|candidate| candidate.id == folder)
        {
            return false;
        }
        let Some(profile) = self
            .profiles
            .iter_mut()
            .find(|profile| profile.id == profile_id)
        else {
            return false;
        };
        let target = folder_id.map(str::to_owned);
        if profile.folder_id == target {
            return false;
        }
        profile.folder_id = target;
        self.persist();
        true
    }

    /// Rename a folder and persist it. Blank names are rejected.
    pub fn rename_folder(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == id) else {
            return false;
        };
        if folder.name != name {
            folder.name = name.to_owned();
            self.persist();
        }
        true
    }

    /// Delete a folder subtree together with every profile filed in it.
    pub fn delete_folder(&mut self, id: &str) -> bool {
        if !self.folders.iter().any(|folder| folder.id == id) {
            return false;
        }
        let subtree = self.descendant_folder_ids(id);
        self.folders.retain(|folder| !subtree.contains(&folder.id));
        let mut removed_ids: Vec<String> = Vec::new();
        self.profiles.retain(|profile| {
            let inside = profile
                .folder_id
                .as_deref()
                .is_some_and(|folder| subtree.contains(folder));
            if inside {
                removed_ids.push(profile.id.clone());
            }
            !inside
        });
        if self
            .selected_id
            .as_deref()
            .is_some_and(|selected| removed_ids.iter().any(|removed| removed == selected))
        {
            self.selected_id = None;
        }
        self.favorite_ids
            .retain(|favorite| !removed_ids.iter().any(|removed| removed == favorite));
        self.persist();
        true
    }

    /// Duplicate a folder subtree with fresh IDs for every folder
    /// and profile in it; the copy lands beside the original.
    pub fn duplicate_folder(&mut self, id: &str) -> Option<SessionFolder> {
        let source = self.folders.iter().find(|folder| folder.id == id)?.clone();
        let folder = SessionFolder {
            id: self.next_folder_id(),
            name: self.unique_folder_name(
                &format!("{} copy", source.name),
                source.parent_id.as_deref(),
            ),
            parent_id: source.parent_id.clone(),
        };
        self.folders.push(folder.clone());
        // Breadth-first: copy each descendant folder (and the
        // profiles filed directly in it) under its new parent.
        let mut queue: Vec<(String, String)> = vec![(source.id.clone(), folder.id.clone())];
        let mut index = 0;
        while index < queue.len() {
            let (old_id, new_id) = queue[index].clone();
            index += 1;
            let originals: Vec<ConnectionProfile> = self
                .profiles
                .iter()
                .filter(|profile| profile.folder_id.as_deref() == Some(old_id.as_str()))
                .cloned()
                .collect();
            for mut copy in originals {
                copy.folder_id = Some(new_id.clone());
                copy.id = self.next_profile_id(copy.transport);
                self.profiles.push(copy);
            }
            let children: Vec<SessionFolder> = self
                .folders
                .iter()
                .filter(|folder| folder.parent_id.as_deref() == Some(old_id.as_str()))
                .cloned()
                .collect();
            for child in children {
                let child_copy = SessionFolder {
                    id: self.next_folder_id(),
                    name: self.unique_folder_name(&child.name, Some(&new_id)),
                    parent_id: Some(new_id.clone()),
                };
                self.folders.push(child_copy.clone());
                queue.push((child.id, child_copy.id));
            }
        }
        self.persist();
        Some(folder)
    }

    fn next_folder_id(&self) -> String {
        let mut sequence = self.folders.len() + 1;
        loop {
            let id = format!("folder-{sequence}");
            if !self.folders.iter().any(|folder| folder.id == id) {
                return id;
            }
            sequence += 1;
        }
    }

    fn unique_folder_name(&self, name: &str, parent_id: Option<&str>) -> String {
        let base = if name.trim().is_empty() {
            "Folder"
        } else {
            name.trim()
        };
        let taken = |candidate: &str| {
            self.folders
                .iter()
                .any(|folder| folder.parent_id.as_deref() == parent_id && folder.name == candidate)
        };
        if !taken(base) {
            return base.to_owned();
        }
        let mut suffix = 2;
        loop {
            let candidate = format!("{base} {suffix}");
            if !taken(&candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Validate, assign an ID, append and persist a connection.
    pub fn add_connection(
        &mut self,
        draft: ConnectionDraft,
    ) -> Result<ConnectionProfile, ExplorerError> {
        let mut profile = draft.into_profile()?;
        // A stale folder choice (folder deleted while the form was
        // open) falls back to the top level.
        if profile
            .folder_id
            .as_deref()
            .is_some_and(|id| !self.folders.iter().any(|folder| folder.id == id))
        {
            profile.folder_id = None;
        }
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
        self.favorite_ids.retain(|id| *id != removed.id);
        self.persist();
        Some(removed)
    }

    /// Rename a profile and persist it. Blank names are rejected.
    pub fn rename_profile(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let Some(profile) = self.profiles.iter_mut().find(|profile| profile.id == id) else {
            return false;
        };
        if profile.name != name {
            profile.name = name.to_owned();
            self.persist();
        }
        true
    }

    /// Duplicate a profile directly after the original, with a fresh
    /// ID and a uniquified "… copy" name. The copy keeps the
    /// original's folder filing but starts unfavorited.
    pub fn duplicate_profile(&mut self, id: &str) -> Option<ConnectionProfile> {
        let index = self.profiles.iter().position(|profile| profile.id == id)?;
        let mut copy = self.profiles[index].clone();
        copy.name = self.unique_profile_name(&format!("{} copy", copy.name));
        copy.id = self.next_profile_id(copy.transport);
        self.profiles.insert(index + 1, copy.clone());
        self.persist();
        Some(copy)
    }

    fn unique_profile_name(&self, base: &str) -> String {
        let taken = |candidate: &str| self.profiles.iter().any(|profile| profile.name == candidate);
        if !taken(base) {
            return base.to_owned();
        }
        let mut suffix = 2;
        loop {
            let candidate = format!("{base} {suffix}");
            if !taken(&candidate) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Validate a draft and replace the profile with `id` in place
    /// (the session Properties editor). The ID, list position,
    /// selection and favorite state are preserved; a stale folder
    /// choice falls back to the top level, like [`Self::add_connection`].
    pub fn update_connection(
        &mut self,
        id: &str,
        draft: ConnectionDraft,
    ) -> Result<ConnectionProfile, ExplorerError> {
        let mut profile = draft.into_profile()?;
        if profile
            .folder_id
            .as_deref()
            .is_some_and(|folder| !self.folders.iter().any(|candidate| candidate.id == folder))
        {
            profile.folder_id = None;
        }
        profile.id = id.to_owned();
        {
            let Some(slot) = self.profiles.iter_mut().find(|candidate| candidate.id == id) else {
                return Err(ExplorerError::NotFound);
            };
            *slot = profile.clone();
        }
        self.persist();
        Ok(profile)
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
        let favorites = match serde_json::to_value(&self.favorite_ids) {
            Ok(value) => value,
            Err(error) => {
                log::warn!("Could not encode favorite connections: {error}");
                return;
            }
        };
        let folders = match serde_json::to_value(&self.folders) {
            Ok(value) => value,
            Err(error) => {
                log::warn!("Could not encode explorer folders: {error}");
                return;
            }
        };
        let mut data = FormData::new();
        data.insert(CONNECTIONS_KEY.to_owned(), value);
        data.insert(FAVORITES_KEY.to_owned(), favorites);
        data.insert(FOLDERS_KEY.to_owned(), folders);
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
