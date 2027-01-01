use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    time::UNIX_EPOCH,
};

use term_terminal::{ConnectionProfile, TransportKind};

/// SSH endpoint used for SFTP listings. Authentication is deliberately left to
/// the system SSH client, just as it is for the terminal's SSH transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SftpConnection {
    pub host: String,
    pub port: u16,
    pub username: String,
}

impl SftpConnection {
    pub fn endpoint(&self) -> String {
        let destination = if self.username.is_empty() {
            self.host.clone()
        } else {
            format!("{}@{}", self.username, self.host)
        };
        let port = if self.port == 0 { 22 } else { self.port };
        format!("{destination}:{port}")
    }
}

/// The filesystem attached to the filer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilerTarget {
    Local,
    Sftp(SftpConnection),
    /// TCP, Telnet and serial terminals do not expose a filesystem.
    Unsupported,
}

/// One row in a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub is_symlink: bool,
    pub size: u64,
    /// Already formatted for display. SFTP supplies its own date format.
    pub modified: Option<String>,
    pub permissions: String,
}

/// A completed directory load, independent of the UI's loading state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedDirectory {
    pub path: String,
    pub entries: Vec<FileEntry>,
}

fn local_home() -> String {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
        .to_string_lossy()
        .into_owned()
}

fn local_path(path: &str) -> PathBuf {
    if path == "~" {
        return PathBuf::from(local_home());
    }
    if let Some(relative) = path.strip_prefix("~/") {
        return PathBuf::from(local_home()).join(relative);
    }
    PathBuf::from(path)
}

fn join_remote(directory: &str, name: &str) -> String {
    if directory.ends_with('/') {
        format!("{directory}{name}")
    } else {
        format!("{directory}/{name}")
    }
}

fn parent_remote(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_owned();
    }
    // `~` has no meaningful parent until SFTP resolves it with `pwd`.
    if trimmed == "~" {
        return "~".to_owned();
    }
    match trimmed.rfind('/') {
        Some(0) => "/".to_owned(),
        Some(index) => trimmed[..index].to_owned(),
        None => ".".to_owned(),
    }
}

fn parent_path_for_target(target: &FilerTarget, path: &str) -> String {
    if matches!(target, FilerTarget::Local) {
        let expanded = local_path(path);
        let path = expanded.as_path();
        return path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
    }
    parent_remote(path)
}

#[cfg(unix)]
fn mode_string(mode: u32) -> String {
    let kind = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let mut text = String::with_capacity(10);
    text.push(kind);
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        text.push(if bits & 4 != 0 { 'r' } else { '-' });
        text.push(if bits & 2 != 0 { 'w' } else { '-' });
        text.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    text
}

#[cfg(unix)]
fn permissions(metadata: &fs::Metadata) -> String {
    use std::os::unix::fs::PermissionsExt;
    mode_string(metadata.permissions().mode())
}

#[cfg(not(unix))]
fn permissions(metadata: &fs::Metadata) -> String {
    if metadata.permissions().readonly() {
        "r--".to_owned()
    } else {
        "rw-".to_owned()
    }
}

fn format_modified(time: std::time::SystemTime) -> Option<String> {
    let duration = time.duration_since(UNIX_EPOCH).ok()?;
    let seconds = i64::try_from(duration.as_secs()).ok()?;
    chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
        .map(|value| value.format("%Y-%m-%d %H:%M").to_string())
}

fn sort_entries(entries: &mut [FileEntry]) {
    entries.sort_by(|left, right| {
        (!left.is_dir)
            .cmp(&(!right.is_dir))
            .then_with(|| {
                left.name
                    .to_lowercase()
                    .cmp(&right.name.to_lowercase())
            })
    });
}

fn load_local(path: &str) -> Result<LoadedDirectory, String> {
    let root = local_path(path)
        .canonicalize()
        .map_err(|error| format!("{path}: {error}"))?;
    let iterator = fs::read_dir(&root).map_err(|error| format!("{}: {error}", root.display()))?;
    let mut entries = Vec::new();
    for entry in iterator {
        let entry = entry.map_err(|error| format!("{}: {error}", root.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let link_metadata = fs::symlink_metadata(entry.path()).ok();
        let is_symlink = link_metadata
            .as_ref()
            .is_some_and(|metadata| metadata.file_type().is_symlink());
        let metadata = if is_symlink {
            fs::metadata(entry.path()).ok().or(link_metadata)
        } else {
            link_metadata
        };
        let Some(metadata) = metadata else {
            continue;
        };
        let is_dir = metadata.is_dir();
        entries.push(FileEntry {
            path: root.join(&name).to_string_lossy().into_owned(),
            name,
            is_dir,
            is_symlink,
            size: if is_dir { 0 } else { metadata.len() },
            modified: metadata.modified().ok().and_then(format_modified),
            permissions: permissions(&metadata),
        });
    }
    sort_entries(&mut entries);
    Ok(LoadedDirectory {
        path: root.to_string_lossy().into_owned(),
        entries,
    })
}

/// Quote one path for OpenSSH's batch SFTP command parser.
fn quote_sftp_path(path: &str) -> String {
    let mut quoted = String::from("\"");
    for character in path.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '"' => quoted.push_str("\\\""),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

fn parse_sftp_entry(line: &str, directory: &str) -> Option<FileEntry> {
    let mut fields = line.split_whitespace();
    let permissions = fields.next()?;
    if permissions.len() < 10
        || !matches!(
            permissions.as_bytes()[0],
            b'-' | b'd' | b'l' | b'b' | b'c' | b'p' | b's'
        )
    {
        return None;
    }
    // links, owner and group are not displayed, but are present in ls -la.
    let _links = fields.next()?;
    let _owner = fields.next()?;
    let _group = fields.next()?;
    let size = fields.next()?.parse::<u64>().ok()?;
    let month = fields.next()?;
    let day = fields.next()?;
    let time_or_year = fields.next()?;
    let raw_name = fields.collect::<Vec<_>>().join(" ");
    if raw_name.is_empty() || raw_name == "." || raw_name == ".." {
        return None;
    }
    let is_symlink = permissions.starts_with('l');
    let name = if is_symlink {
        raw_name
            .split(" -> ")
            .next()
            .unwrap_or(raw_name.as_str())
            .to_owned()
    } else {
        raw_name
    };
    let is_dir = permissions.starts_with('d');
    Some(FileEntry {
        path: join_remote(directory, &name),
        name,
        is_dir,
        is_symlink,
        size: if is_dir { 0 } else { size },
        modified: Some(format!("{month} {day} {time_or_year}")),
        permissions: permissions.to_owned(),
    })
}

fn parse_sftp_listing(output: &str, requested_path: &str) -> LoadedDirectory {
    let directory = output
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("Remote working directory:")
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| requested_path.to_owned());
    let mut entries: Vec<FileEntry> = output
        .lines()
        .filter_map(|line| parse_sftp_entry(line, &directory))
        .collect();
    sort_entries(&mut entries);
    LoadedDirectory {
        path: directory,
        entries,
    }
}

fn load_sftp(connection: &SftpConnection, path: &str) -> Result<LoadedDirectory, String> {
    let host = connection.host.trim();
    if host.is_empty() {
        return Err("SFTP host is required".to_owned());
    }
    if path.chars().any(|character| matches!(character, '\r' | '\n' | '\0')) {
        return Err("SFTP path contains an invalid control character".to_owned());
    }
    let port = if connection.port == 0 { 22 } else { connection.port };
    let destination = if connection.username.is_empty() {
        host.to_owned()
    } else {
        format!("{}@{host}", connection.username)
    };
    if destination.starts_with('-') {
        return Err("SFTP destination is invalid".to_owned());
    }
    let requested_path = if path.trim().is_empty() {
        "~"
    } else {
        path.trim()
    };
    // Keep tilde expansion out of the quoted-path parser. The first `cd ~`
    // is a constant command; any user-supplied relative path is quoted.
    let mut script = String::new();
    if requested_path == "~" {
        script.push_str("cd ~\n");
    } else if let Some(relative) = requested_path.strip_prefix("~/") {
        script.push_str("cd ~\n");
        if !relative.is_empty() {
            script.push_str("cd ");
            script.push_str(&quote_sftp_path(relative));
            script.push('\n');
        }
    } else {
        script.push_str("cd ");
        script.push_str(&quote_sftp_path(requested_path));
        script.push('\n');
    }
    script.push_str("pwd\nls -la\n");
    let output = Command::new("sftp")
        .arg("-o")
        .arg("BatchMode=yes")
        .arg("-P")
        .arg(port.to_string())
        .arg("-b")
        .arg("-")
        .arg(&destination)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(script.as_bytes())?;
            }
            child.wait_with_output()
        })
        .map_err(|error| format!("Could not run sftp: {error}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if error.is_empty() {
            format!("SFTP listing failed with status {}", output.status)
        } else {
            error
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_sftp_listing(&stdout, requested_path))
}

/// Load a directory synchronously. The UI may move this call to a worker
/// thread; no GPUI types are involved in the filesystem operation.
pub fn load_directory(
    target: &FilerTarget,
    path: &str,
) -> Result<LoadedDirectory, String> {
    match target {
        FilerTarget::Local => load_local(path),
        FilerTarget::Sftp(connection) => load_sftp(connection, path),
        FilerTarget::Unsupported => Err("This terminal has no filesystem".to_owned()),
    }
}

/// Spawn a directory worker and return its result channel. This is the
/// UI-independent equivalent of the view's former thread/channel setup.
pub fn spawn_directory_load(
    target: FilerTarget,
    path: String,
) -> async_channel::Receiver<Result<LoadedDirectory, String>> {
    let (sender, receiver) =
        async_channel::bounded::<Result<LoadedDirectory, String>>(1);
    let worker_sender = sender.clone();
    let spawn = std::thread::Builder::new()
        .name("termx-filer".to_owned())
        .spawn(move || {
            let result = load_directory(&target, &path);
            let _ = worker_sender.try_send(result);
        });
    if let Err(error) = spawn {
        let _ = sender.try_send(Err(error.to_string()));
    }
    drop(sender);
    receiver
}

/// Filesystem navigation state, independent of GPUI and asynchronous UI
/// loading. The view applies completed loads through [`FilerModel::apply_load`].
#[derive(Clone, Debug)]
pub struct FilerModel {
    target: FilerTarget,
    path: String,
    entries: Vec<FileEntry>,
    selected: Option<usize>,
    history: Vec<String>,
    history_index: usize,
    followed_profile: Option<ConnectionProfile>,
}

impl FilerModel {
    pub fn new() -> Self {
        let path = local_home();
        Self {
            target: FilerTarget::Local,
            path: path.clone(),
            entries: Vec::new(),
            selected: None,
            history: vec![path],
            history_index: 0,
            followed_profile: None,
        }
    }

    pub fn target(&self) -> &FilerTarget {
        &self.target
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn entries(&self) -> &[FileEntry] {
        &self.entries
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn history(&self) -> &[String] {
        &self.history
    }

    pub fn history_index(&self) -> usize {
        self.history_index
    }

    /// Follow a terminal profile. Returns `true` when the target changed and
    /// the view should start a new directory load.
    pub fn set_profile(&mut self, profile: &ConnectionProfile) -> bool {
        if self.followed_profile.as_ref() == Some(profile) {
            return false;
        }
        let (target, path) = match profile.transport {
            TransportKind::Tty => {
                let path = profile
                    .initial_cwd
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .filter(|path| !path.is_empty())
                    .unwrap_or_else(local_home);
                (FilerTarget::Local, path)
            }
            TransportKind::Ssh => (
                FilerTarget::Sftp(SftpConnection {
                    host: profile.host.clone(),
                    port: if profile.port == 0 { 22 } else { profile.port },
                    username: profile.username.clone(),
                }),
                "~".to_owned(),
            ),
            _ => (FilerTarget::Unsupported, String::new()),
        };
        self.followed_profile = Some(profile.clone());
        self.replace_target(target, path);
        true
    }

    /// Set an explicit target, useful for embedders that do not use Explorer.
    pub fn set_target(&mut self, target: FilerTarget, path: impl Into<String>) {
        self.followed_profile = None;
        self.replace_target(target, path);
    }

    fn replace_target(&mut self, target: FilerTarget, path: impl Into<String>) {
        let path = path.into();
        self.target = target;
        self.path = path.clone();
        self.entries.clear();
        self.selected = None;
        self.history = vec![path.clone()];
        self.history_index = 0;
    }

    /// Navigate to a new path. Returns `false` for an empty or unchanged path;
    /// the UI can use that case to refresh the current directory instead.
    pub fn navigate(&mut self, path: &str) -> bool {
        let path = path.trim();
        if path.is_empty() || path == self.path.as_str() {
            return false;
        }
        let path = path.to_owned();
        self.history.truncate(self.history_index + 1);
        if self.history.last().map(String::as_str) != Some(path.as_str()) {
            self.history.push(path.clone());
        }
        self.history_index = self.history.len() - 1;
        self.path = path;
        self.clear_entries();
        true
    }

    pub fn go_back(&mut self) -> bool {
        if self.history_index == 0 {
            return false;
        }
        self.history_index -= 1;
        self.path = self.history[self.history_index].clone();
        self.clear_entries();
        true
    }

    pub fn go_forward(&mut self) -> bool {
        if self.history_index + 1 >= self.history.len() {
            return false;
        }
        self.history_index += 1;
        self.path = self.history[self.history_index].clone();
        self.clear_entries();
        true
    }

    pub fn parent_path(&self) -> String {
        parent_path_for_target(&self.target, &self.path)
    }

    pub fn home_path(&self) -> String {
        match &self.target {
            FilerTarget::Local => local_home(),
            _ => "~".to_owned(),
        }
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.entries.len() {
            return false;
        }
        self.selected = Some(index);
        true
    }

    /// Apply a completed worker result to the navigation model.
    pub fn apply_load(&mut self, loaded: LoadedDirectory) {
        let LoadedDirectory { path, entries } = loaded;
        self.path = path;
        if let Some(current) = self.history.get_mut(self.history_index) {
            *current = self.path.clone();
        }
        self.entries = entries;
        self.selected = None;
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    pub fn clear_entries(&mut self) {
        self.entries.clear();
        self.selected = None;
    }

    /// Synchronous convenience API for non-GPUI embedders.
    pub fn load(&self) -> Result<LoadedDirectory, String> {
        load_directory(&self.target, &self.path)
    }
}

impl Default for FilerModel {
    fn default() -> Self {
        Self::new()
    }
}
