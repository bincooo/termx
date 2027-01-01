//! Read-only system command history and in-memory frequency ranking.
//!
//! The terminal itself remains responsible for its own history file.  This
//! module only reads the history belonging to the local shell and keeps the
//! resulting counts in memory for the current TermX process.  In particular,
//! it never writes a history file or a TermX persistence store.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{ConnectionProfile, TransportKind};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryFormat {
    Lines,
    Fish,
}

impl CommandHistory {
    /// Read the local shell's history without modifying it.
    ///
    /// Remote transports do not have access to the remote shell's filesystem,
    /// so they start with an empty in-memory history rather than accidentally
    /// presenting the local user's commands on a remote host.
    #[must_use]
    pub fn load(profile: &ConnectionProfile) -> Self {
        let mut history = Self::default();
        if profile.transport != TransportKind::Tty {
            return history;
        }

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
        history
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
}
