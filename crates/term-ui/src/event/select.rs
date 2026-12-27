//! Generic keyboard handling for select (dropdown) controls.
//!
//! The select shells in `form.rs` are presentation only: the caller owns
//! the open state, the option list and the highlighted index. This module
//! owns the shared key semantics — which keystrokes confirm or cancel an
//! open popup, and how highlight movement clamps at both ends — so dialog
//! code does not re-derive the same match per select field.
use super::keyboard::{
    is_activation_key, is_down_key, is_end_key, is_escape_key, is_home_key, is_up_key,
};
use gpui::Keystroke;

/// What a keystroke means to an open select popup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectKey {
    /// Confirm the highlighted option (Enter, Return or Space).
    Confirm,
    /// Close without confirming (Escape).
    Cancel,
    /// Move the highlight within the option list.
    Move(SelectMove),
}

/// Highlight movement within an option list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectMove {
    Up,
    Down,
    Home,
    End,
}

impl SelectMove {
    /// New highlight index after the move over `count` options, clamped to
    /// `0..count` without wrapping; `0` when the list is empty. A stale
    /// `current` past the end is clamped first.
    pub fn apply(self, current: usize, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        let current = current.min(count - 1);
        match self {
            SelectMove::Up => current.saturating_sub(1),
            SelectMove::Down => (current + 1).min(count - 1),
            SelectMove::Home => 0,
            SelectMove::End => count - 1,
        }
    }
}

/// Classifies `ks` for an open select popup; unmapped keys return `None`
/// so the caller can pass them on (for example Tab to the next field).
#[must_use]
pub fn select_key(ks: &Keystroke) -> Option<SelectKey> {
    if is_activation_key(ks) {
        Some(SelectKey::Confirm)
    } else if is_escape_key(ks) {
        Some(SelectKey::Cancel)
    } else if is_up_key(ks) {
        Some(SelectKey::Move(SelectMove::Up))
    } else if is_down_key(ks) {
        Some(SelectKey::Move(SelectMove::Down))
    } else if is_home_key(ks) {
        Some(SelectKey::Move(SelectMove::Home))
    } else if is_end_key(ks) {
        Some(SelectKey::Move(SelectMove::End))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ks(key: &str) -> Keystroke {
        Keystroke {
            key: key.into(),
            key_char: None,
            ..Default::default()
        }
    }

    #[test]
    fn classifies_confirm_cancel_and_moves() {
        for key in ["enter", "return", "space"] {
            assert_eq!(select_key(&ks(key)), Some(SelectKey::Confirm), "{key}");
        }
        assert_eq!(select_key(&ks("escape")), Some(SelectKey::Cancel));
        assert_eq!(select_key(&ks("up")), Some(SelectKey::Move(SelectMove::Up)));
        assert_eq!(
            select_key(&ks("arrowdown")),
            Some(SelectKey::Move(SelectMove::Down))
        );
        assert_eq!(select_key(&ks("home")), Some(SelectKey::Move(SelectMove::Home)));
        assert_eq!(select_key(&ks("end")), Some(SelectKey::Move(SelectMove::End)));
        assert_eq!(select_key(&ks("tab")), None);
        assert_eq!(select_key(&ks("a")), None);
    }

    #[test]
    fn move_clamps_at_ends_without_wrapping() {
        assert_eq!(SelectMove::Up.apply(0, 3), 0);
        assert_eq!(SelectMove::Up.apply(2, 3), 1);
        assert_eq!(SelectMove::Down.apply(2, 3), 2);
        assert_eq!(SelectMove::Down.apply(0, 3), 1);
        assert_eq!(SelectMove::Home.apply(2, 3), 0);
        assert_eq!(SelectMove::End.apply(0, 3), 2);
        assert_eq!(SelectMove::Down.apply(99, 3), 2);
        assert_eq!(SelectMove::End.apply(0, 0), 0);
    }
}
