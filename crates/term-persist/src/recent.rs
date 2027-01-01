//! Recently opened sessions, shown in the Session > Open Recent submenu.
//!
//! The list lives in `recent.json` beside the other documents. Entries are
//! keyed by profile id, newest first, and capped at [`RECENT_LIMIT`].

use serde::{Deserialize, Serialize};

/// Most entries kept in the recent list.
pub const RECENT_LIMIT: usize = 10;

/// One recently opened session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentSession {
    /// Profile id, used to recognise a session that is opened again.
    pub id: String,
    /// Display name of the profile.
    pub name: String,
    /// Transport key such as `"local"`, `"ssh"`, `"tcp"`, `"serial"` or `"telnet"`.
    pub transport: String,
}

/// Document model for `recent.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentSessions {
    pub items: Vec<RecentSession>,
}

impl RecentSessions {
    /// Move `session` to the front, dropping any older entry with the same id.
    pub fn record(&mut self, session: RecentSession) {
        self.items.retain(|item| item.id != session.id);
        self.items.insert(0, session);
        self.items.truncate(RECENT_LIMIT);
    }

    /// Remove every entry.
    pub fn clear(&mut self) {
        self.items.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> RecentSession {
        RecentSession {
            id: id.to_owned(),
            name: id.to_owned(),
            transport: "local".to_owned(),
        }
    }

    #[test]
    fn record_moves_existing_entry_to_front() {
        let mut recent = RecentSessions::default();
        recent.record(entry("a"));
        recent.record(entry("b"));
        recent.record(entry("a"));
        let ids: Vec<&str> = recent.items.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }

    #[test]
    fn record_caps_the_list() {
        let mut recent = RecentSessions::default();
        for index in 0..RECENT_LIMIT + 5 {
            recent.record(entry(&index.to_string()));
        }
        assert_eq!(recent.items.len(), RECENT_LIMIT);
        assert_eq!(recent.items[0].id, (RECENT_LIMIT + 4).to_string());
    }
}
