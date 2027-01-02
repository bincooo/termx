//! Read-only system command history and in-memory frequency ranking.
//!
//! The terminal itself remains responsible for its own history file.  This
//! module only reads the history belonging to the session's shell — local
//! history files for TTY sessions, and best-effort over a separate
//! BatchMode ssh exec for SSH sessions — and keeps the resulting counts in
//! memory for the current TermX process.  In particular, it never writes a
//! history file or a TermX persistence store.

use std::collections::HashSet;
use std::fs;
use std::sync::{Arc, Mutex};
use std::path::{Path, PathBuf};

use crate::model::{ConnectionProfile, ProxyKind, SshAuthMethod, TransportKind};

/// The maximum number of commands shown by the terminal history dropdown.
pub const HISTORY_SUGGESTION_LIMIT: usize = 5;

/// One ranked command and the number of times it occurs in the loaded history
/// plus the current in-memory session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySuggestion {
    pub command: String,
    pub uses: usize,
}

#[derive(Clone, Debug)]
struct HistoryCommand {
    command: String,
    uses: usize,
    // A sequence number is sufficient for a recency tie-breaker.  It does not
    // need to be persisted or exposed as a wall-clock timestamp.
    last_used: u64,
}

/// Commands loaded from the system history, ranked without any persistent
/// frequency database.
#[derive(Clone, Debug, Default)]
pub struct CommandHistory {
    commands: Vec<HistoryCommand>,
    next_sequence: u64,
    /// Commands fetched asynchronously from a remote SSH host's history
    /// files by the side-channel ssh exec, awaiting merge into `commands`.
    /// The inner `None` means the fetch has not delivered yet; drained on
    /// the next `record` / `drain_pending_remote`. An `Err` delivery means
    /// the side channel was rejected (e.g. password-only servers) and the
    /// in-band fetch through the live session may still deliver instead.
    pending_remote: Option<Arc<Mutex<Option<Result<Vec<String>, String>>>>>,
    /// A remote delivery (either channel) has been merged; the first one
    /// wins so counts are never double-counted.
    remote_fetch_done: bool,
    /// The in-band fetch through the live session has been requested.
    inband_requested: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryFormat {
    Lines,
    Fish,
}

impl CommandHistory {
    /// Read the session shell's history without modifying it.
    ///
    /// TTY sessions read the local shell's history files. SSH sessions have
    /// no local filesystem access to the remote shell's files, so they fetch
    /// them best-effort over a separate BatchMode ssh exec on a background
    /// thread (agent/key authentication only — the interactive session's
    /// password is never stored or reused here) and merge the result on the
    /// next record/refresh. When the side channel is rejected (password-only
    /// servers), the UI instead requests an in-band fetch through the live
    /// session (see `merge_remote_commands`). Any failure leaves an empty
    /// in-memory history, as before; local commands are never presented on
    /// a remote host.
    #[must_use]
    pub fn load(profile: &ConnectionProfile) -> Self {
        let mut history = Self::default();
        match profile.transport {
            TransportKind::Tty => {
                let format = history_format(profile);
                for path in history_paths(profile) {
                    // A history file is an input only.  Lossy decoding keeps a single
                    // invalid byte from hiding all other commands in the file.
                    let Ok(bytes) = fs::read(path) else {
                        continue;
                    };
                    let contents = String::from_utf8_lossy(&bytes);
                    for command in parse_history(&contents, format) {
                        history.add_loaded(command);
                    }
                }
            }
            TransportKind::Ssh => {
                let pending = Arc::new(Mutex::new(None));
                history.pending_remote = Some(Arc::clone(&pending));
                let profile = profile.clone();
                let _ = std::thread::Builder::new()
                    .name("termx-remote-history".to_owned())
                    .spawn(move || {
                        let commands = fetch_remote_history(&profile);
                        if let Ok(mut slot) = pending.lock() {
                            *slot = Some(commands);
                        }
                    });
            }
            _ => {}
        }
        history
    }

    /// Merge asynchronously fetched remote commands, if delivery finished.
    /// No-op while the fetch is still running or after it was drained. A
    /// failed side-channel delivery only clears the pending slot, leaving
    /// room for the in-band fetch to deliver instead.
    pub fn drain_pending_remote(&mut self) {
        if self.remote_fetch_done {
            return;
        }
        let Some(pending) = self.pending_remote.clone() else {
            return;
        };
        let fetched = match pending.lock() {
            Ok(mut slot) => slot.take(),
            Err(_) => None,
        };
        match fetched {
            Some(Ok(commands)) => self.merge_remote_commands(commands),
            Some(Err(_)) => {
                self.pending_remote = None;
            }
            None => {}
        }
    }

    /// Whether a remote delivery (side channel or in-band) has merged.
    #[must_use]
    pub fn remote_fetch_done(&self) -> bool {
        self.remote_fetch_done
    }

    /// Whether the side-channel fetch has finished (delivered or failed).
    #[must_use]
    pub fn side_fetch_exhausted(&self) -> bool {
        self.pending_remote.is_none()
    }

    /// Whether an in-band fetch through the live session was requested.
    #[must_use]
    pub fn inband_requested(&self) -> bool {
        self.inband_requested
    }

    /// Record that the in-band fetch through the live session was requested.
    pub fn note_inband_requested(&mut self) {
        self.inband_requested = true;
    }

    /// Merge commands delivered by a remote fetch (either channel). The
    /// first delivery wins; later deliveries are ignored so frequency
    /// counts are never double-counted.
    pub fn merge_remote_commands(&mut self, commands: Vec<String>) {
        if self.remote_fetch_done {
            return;
        }
        self.remote_fetch_done = true;
        self.pending_remote = None;
        let merged = commands.len();
        for command in commands {
            self.add_loaded(command);
        }
        log::info!(
            "merged {merged} remote history commands ({} in history now)",
            self.commands.len()
        );
    }

    /// Build a history from already parsed commands.  This is also useful for
    /// previews and tests; it performs no I/O.
    #[must_use]
    pub fn from_commands<I, S>(commands: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut history = Self::default();
        for command in commands {
            history.add_loaded(command.into());
        }
        history
    }

    /// Record a command executed in this TermX process.  The count is deliberately
    /// memory-only; the shell remains responsible for its own history persistence.
    pub fn record(&mut self, command: &str) {
        self.drain_pending_remote();
        if !is_insertable_command(command) {
            return;
        }
        self.next_sequence = self.next_sequence.wrapping_add(1).max(1);
        let sequence = self.next_sequence;
        if let Some(entry) = self
            .commands
            .iter_mut()
            .find(|entry| entry.command == command)
        {
            entry.uses = entry.uses.saturating_add(1);
            entry.last_used = sequence;
        } else {
            self.commands.push(HistoryCommand {
                command: command.to_owned(),
                uses: 1,
                last_used: sequence,
            });
        }
    }

    /// Return up to `limit` commands matching `prefix`, with the most frequent
    /// commands first.  Recency breaks frequency ties and the command text makes
    /// the result deterministic when both are equal.
    #[must_use]
    pub fn suggestions(&self, prefix: &str, limit: usize) -> Vec<HistorySuggestion> {
        if limit == 0 {
            return Vec::new();
        }
        let mut matches: Vec<_> = self
            .commands
            .iter()
            .filter(|entry| entry.command.starts_with(prefix))
            .collect();
        matches.sort_by(|left, right| {
            right
                .uses
                .cmp(&left.uses)
                .then_with(|| right.last_used.cmp(&left.last_used))
                .then_with(|| left.command.cmp(&right.command))
        });
        matches
            .into_iter()
            .take(limit)
            .map(|entry| HistorySuggestion {
                command: entry.command.clone(),
                uses: entry.uses,
            })
            .collect()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    fn add_loaded(&mut self, command: String) {
        if !is_insertable_command(&command) {
            return;
        }
        self.next_sequence = self.next_sequence.wrapping_add(1).max(1);
        let sequence = self.next_sequence;
        if let Some(entry) = self
            .commands
            .iter_mut()
            .find(|entry| entry.command == command)
        {
            entry.uses = entry.uses.saturating_add(1);
            entry.last_used = sequence;
        } else {
            self.commands.push(HistoryCommand {
                command,
                uses: 1,
                last_used: sequence,
            });
        }
    }
}

/// A command can be inserted as one line without accidentally executing a
/// multiline history entry when the user selects it.
fn is_insertable_command(command: &str) -> bool {
    !command.trim().is_empty() && !command.chars().any(char::is_control)
}

fn history_format(profile: &ConnectionProfile) -> HistoryFormat {
    let shell = profile
        .shell
        .as_deref()
        .and_then(|shell| Path::new(shell).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if shell.contains("fish") {
        HistoryFormat::Fish
    } else {
        HistoryFormat::Lines
    }
}

fn history_paths(profile: &ConnectionProfile) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |path: PathBuf| {
        if !path.as_os_str().is_empty() && seen.insert(path.clone()) {
            paths.push(path);
        }
    };

    // HISTFILE is the shell's explicit override and may point outside HOME.
    if let Some(path) = std::env::var_os("HISTFILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
    {
        push(path);
    }

    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let shell = profile
        .shell
        .as_deref()
        .and_then(|shell| Path::new(shell).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let relative = if shell.contains("bash") {
        Some(PathBuf::from(".bash_history"))
    } else if shell.contains("zsh") {
        Some(PathBuf::from(".zsh_history"))
    } else if shell.contains("fish") {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| home.as_ref().map(|home| home.join(".local/share")));
        data_home.map(|home| home.join("fish/fish_history"))
    } else if shell.contains("sh") {
        Some(PathBuf::from(".sh_history"))
    } else {
        Some(PathBuf::from(".history"))
    };
    if let (Some(home), Some(relative)) = (home, relative) {
        push(home.join(relative));
    }
    paths
}

/// Fetch command history from a remote SSH host with a one-shot,
/// non-interactive ssh exec. Returns an empty vec on any failure (unknown
/// host key, password-only authentication, unreachable host, non-POSIX
/// remote shell). The history files are only read, never modified.
fn fetch_remote_history(profile: &ConnectionProfile) -> Result<Vec<String>, String> {
    if profile.host.trim().is_empty() {
        return Err("empty SSH host".to_owned());
    }
    // The side channel races the interactive session: on a first connection
    // the host key is only trusted (and written to known_hosts) after the
    // user answers the confirmation dialog, so early attempts can fail with
    // "Host key verification failed". Retry a few times over ~20 seconds;
    // a successful exec (even with no history files present) stops the loop.
    let mut last_error = "remote history fetch failed".to_owned();
    for delay_secs in [0_u64, 5, 15] {
        if delay_secs > 0 {
            std::thread::sleep(std::time::Duration::from_secs(delay_secs));
        }
        match try_fetch_remote_history(profile) {
            Ok(commands) => return Ok(commands),
            Err(error) => {
                log::warn!("remote history fetch failed: {error}");
                last_error = error;
            }
        }
    }
    Err(last_error)
}

fn try_fetch_remote_history(profile: &ConnectionProfile) -> Result<Vec<String>, String> {
    if profile.host.trim().is_empty() {
        return Err("empty SSH host".to_owned());
    }
    let port = if profile.port == 0 { 22 } else { profile.port };
    let destination = if profile.username.is_empty() {
        profile.host.clone()
    } else {
        format!("{}@{}", profile.username, profile.host)
    };
    // Section markers split the concatenated files so each parses with its
    // own format; `tail` bounds the output. BatchMode guarantees ssh never
    // stops to prompt (host key or password) in this side channel.
    const REMOTE_SCRIPT: &str = "echo __TERMX_HISTORY__:$HOME/.bash_history; tail -n 5000 $HOME/.bash_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.zsh_history; tail -n 5000 $HOME/.zsh_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.local/share/fish/fish_history; tail -n 5000 $HOME/.local/share/fish/fish_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.sh_history; tail -n 5000 $HOME/.sh_history 2>/dev/null";
    let mut args: Vec<String> = vec![
        "-o".to_owned(),
        "BatchMode=yes".to_owned(),
        "-o".to_owned(),
        "ConnectTimeout=10".to_owned(),
        "-p".to_owned(),
        port.to_string(),
    ];
    // A saved private key is the one saved credential a BatchMode exec can
    // reuse; passwords cannot be answered here, so password hosts still
    // rely on the in-band fetch through the live session.
    if profile.auth_method == SshAuthMethod::PrivateKey
        && let Some(key) = profile
            .private_key
            .as_deref()
            .filter(|key| !key.is_empty())
    {
        args.push("-i".to_owned());
        args.push(key.to_string_lossy().into_owned());
        args.push("-o".to_owned());
        args.push("IdentitiesOnly=yes".to_owned());
        args.push("-o".to_owned());
        args.push("PreferredAuthentications=publickey".to_owned());
    }
    if profile.proxy.kind == ProxyKind::JumpHost {
        let jumps = profile.jump_hosts_spec();
        if !jumps.is_empty() {
            args.push("-J".to_owned());
            args.push(jumps);
        }
    }
    args.push("--".to_owned());
    args.push(destination);
    args.push(REMOTE_SCRIPT.to_owned());
    let output = std::process::Command::new("ssh").args(&args).output()
        .map_err(|e| format!("cannot run ssh: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first = stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("ssh exited unsuccessfully");
        return Err(first.trim().chars().take(300).collect());
    }
    Ok(parse_remote_history(&String::from_utf8_lossy(&output.stdout)))
}

/// Split the marker-delimited remote history output into per-file sections
/// and parse each with its own format. Anything before the first marker
/// (MOTD and similar banners) is ignored.
pub(crate) fn parse_remote_history(contents: &str) -> Vec<String> {
    const MARKER: &str = "__TERMX_HISTORY__:";
    let mut commands = Vec::new();
    let mut section: Option<HistoryFormat> = None;
    let mut text = String::new();
    for line in contents.lines() {
        // Printed marker lines open a section. They can be glued to a
        // preceding prompt on the same line, so search the line instead
        // of requiring a prefix match. Echoed-input artifacts must not
        // open one: the typed script line (marker preceded by `echo `)
        // and its wrapped fragments (the remainder still holds the
        // unexpanded `$HOME` / `;` separators, unlike a printed path).
        if let Some(marker_at) = line.find(MARKER) {
            let before = &line[..marker_at];
            let path = &line[marker_at + MARKER.len()..];
            if before.ends_with("echo ") || path.contains('$') || path.contains(';') {
                continue;
            }
            if let Some(format) = section {
                commands.extend(parse_history(&text, format));
                text.clear();
            }
            let path = path.trim_end();
            section = Some(if path.ends_with("fish_history") {
                HistoryFormat::Fish
            } else {
                HistoryFormat::Lines
            });
            continue;
        }
        if section.is_some() {
            text.push_str(line);
            text.push('\n');
        }
    }
    if let Some(format) = section {
        commands.extend(parse_history(&text, format));
    }
    commands
}

/// Parse the line-oriented Bash/Zsh formats and Fish's YAML-like history.
/// Zsh extended-history prefixes (`timestamp:duration;command`) are recognized
/// in either line-oriented file.
fn parse_history(contents: &str, format: HistoryFormat) -> Vec<String> {
    if format == HistoryFormat::Fish {
        return parse_fish_history(contents);
    }
    contents.lines().filter_map(parse_line_history).collect()
}

fn parse_line_history(line: &str) -> Option<String> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.trim().is_empty() {
        return None;
    }
    // Bash can store HISTTIMEFORMAT timestamps as comment-looking lines.
    if let Some(timestamp) = line.strip_prefix('#') {
        if !timestamp.trim().is_empty()
            && timestamp.trim().chars().all(|ch| ch.is_ascii_digit())
        {
            return None;
        }
    }
    let command = parse_zsh_extended_line(line).unwrap_or(line);
    is_insertable_command(command).then(|| command.to_owned())
}

fn parse_zsh_extended_line(line: &str) -> Option<&str> {
    let (prefix, command) = line.split_once(';')?;
    let mut parts = prefix.split(':');
    let timestamp = parts.next()?;
    let duration = parts.next()?;
    if parts.next().is_some()
        || timestamp.is_empty()
        || duration.is_empty()
        || !timestamp.chars().all(|ch| ch.is_ascii_digit())
        || !duration.chars().all(|ch| ch.is_ascii_digit())
    {
        return None;
    }
    Some(command)
}

fn parse_fish_history(contents: &str) -> Vec<String> {
    contents
        .lines()
        .filter_map(|line| {
            let value = line.trim().strip_prefix("- cmd:")?.trim();
            let command = unquote_fish_value(value);
            is_insertable_command(&command).then_some(command)
        })
        .collect()
}

fn unquote_fish_value(value: &str) -> String {
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        // Fish history commonly uses YAML single quotes.  Handle the simple
        // double-quoted escapes as well without pulling in a YAML dependency.
        let inner = &value[1..value.len() - 1];
        let mut result = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                result.push(ch);
                continue;
            }
            match chars.next() {
                Some('n') => result.push('\n'),
                Some('r') => result.push('\r'),
                Some('t') => result.push('\t'),
                Some('\\') => result.push('\\'),
                Some('"') => result.push('"'),
                Some(other) => {
                    result.push('\\');
                    result.push(other);
                }
                None => result.push('\\'),
            }
        }
        return result;
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_by_frequency_then_recency_and_limits_results() {
        let history = CommandHistory::from_commands([
            "pwd",
            "git status",
            "ls",
            "git status",
            "ls",
            "git status",
            "ls",
        ]);
        let suggestions = history.suggestions("", HISTORY_SUGGESTION_LIMIT);
        assert_eq!(suggestions.len(), 3);
        assert_eq!(suggestions[0].command, "ls");
        assert_eq!(suggestions[0].uses, 3);
        assert_eq!(suggestions[1].command, "git status");
        assert_eq!(suggestions[1].uses, 3);
        assert_eq!(suggestions[2].command, "pwd");
    }

    #[test]
    fn filters_by_prefix_and_counts_new_session_usage_in_memory() {
        let mut history = CommandHistory::from_commands(["git status", "git diff", "ls"]);
        history.record("git diff");
        history.record("git diff");
        let suggestions = history.suggestions("git ", 5);
        assert_eq!(suggestions[0].command, "git diff");
        assert_eq!(suggestions[0].uses, 3);
        assert_eq!(suggestions[1].command, "git status");
        assert!(history.suggestions("git ", 1).len() == 1);
    }

    #[test]
    fn parses_zsh_extended_history_and_skips_timestamps() {
        let commands = parse_history(
            "#1700000000\n1700000001:0;git status\n1700000002:12;ls -la\n",
            HistoryFormat::Lines,
        );
        assert_eq!(
            commands,
            vec![String::from("git status"), String::from("ls -la")]
        );
    }

    #[test]
    fn parses_fish_history_without_writing_it() {
        let commands = parse_history(
            "- cmd: git status\n  when: 1700000000\n- cmd: 'it''s here'\n",
            HistoryFormat::Fish,
        );
        assert_eq!(
            commands,
            vec![String::from("git status"), String::from("it's here")]
        );
    }

    #[test]
    fn multiline_entries_are_not_offered_for_insert() {
        let history = CommandHistory::from_commands(["echo one\necho two", "ls"]);
        assert_eq!(history.suggestions("", 5).len(), 1);
        assert_eq!(history.suggestions("", 5)[0].command, "ls");
    }

    #[test]
    fn remote_history_sections_parse_by_file_format() {
        let text = "motd noise\n__TERMX_HISTORY__:/home/u/.bash_history\ngit status\n#1700000000\nls -la\n__TERMX_HISTORY__:/home/u/.local/share/fish/fish_history\n- cmd: cargo build\n";
        assert_eq!(
            parse_remote_history(text),
            vec![
                "git status".to_owned(),
                "ls -la".to_owned(),
                "cargo build".to_owned()
            ]
        );
    }

    #[test]
    fn drain_pending_remote_merges_exactly_once() {
        let mut history = CommandHistory::default();
        history.pending_remote = Some(Arc::new(Mutex::new(Some(Ok(vec!["cargo test".to_owned()])))));
        history.drain_pending_remote();
        assert_eq!(history.suggestions("", 5)[0].command, "cargo test");
        history.drain_pending_remote();
        assert_eq!(history.suggestions("", 5)[0].uses, 1);
    }

    #[test]
    fn side_failure_leaves_room_for_inband_delivery() {
        let mut history = CommandHistory::default();
        history.pending_remote = Some(Arc::new(Mutex::new(Some(Err(
            "Permission denied".to_owned(),
        )))));
        history.drain_pending_remote();
        assert!(!history.remote_fetch_done());
        assert!(history.side_fetch_exhausted());

        history.merge_remote_commands(vec!["docker ps".to_owned()]);
        assert!(history.remote_fetch_done());
        // A later duplicate delivery (either channel) must not double-count.
        history.merge_remote_commands(vec!["docker ps".to_owned()]);
        assert_eq!(history.suggestions("", 5)[0].uses, 1);
    }

    #[test]
    fn remote_history_ignores_echoed_script_and_tolerates_glued_markers() {
        // The captured in-band stream starts with the echoed fetch script;
        // printed markers may be glued to the prompt on the same line.
        let text = "echo __TERMX_HISTORY__:$HOME/.bash_history; tail -n 5000 $HOME/.bash_history 2>/dev/null; echo __TERMX_HISTORY__:$HOME/.zsh_history\nuser@host:~$ __TERMX_HISTORY__:/home/u/.bash_history\ngit status\nls -la\n__TERMX_HISTORY__:/home/u/.zsh_history\n";
        assert_eq!(
            parse_remote_history(text),
            vec!["git status".to_owned(), "ls -la".to_owned()]
        );
    }
}
