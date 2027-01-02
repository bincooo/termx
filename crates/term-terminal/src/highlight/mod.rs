//! Keyword highlighting with a single-pass lexer, adapted from the
//! token+lexer approach (`core/tokenizer/lexer.go` in xllm-go/bypass)
//! to the gpui branch's keyword semantics (`term-vt/src/highlight.rs`).
//!
//! The row text is lexed once into tokens (chunks, quoted strings,
//! brackets, punctuation); each token is then classified in gpui rule
//! order — URL/path shielding first, then permission strings, options,
//! UUIDs, times/dates, addresses, keyword words and phrases, numbers,
//! and prompt/bracket markers. This replaces the gpui port's 23 regex
//! scans per row with one O(n) pass.
//!
//! A match covering any ineligible cell (explicit colour, inverse,
//! dim or hidden) is discarded whole, so application colours are never
//! rewritten. URL/path spans carry no colour: they only shield their
//! bytes from later classification.

use term_theme::KeywordKind;

/// Cell range inside a single viewport row; end is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeywordMatch {
    pub start_col: u16,
    pub end_col: u16,
    pub kind: KeywordKind,
}

/// One non-spacer cell's byte range within the row text.
struct ColInfo {
    col: u16,
    start: usize,
    end: usize,
    width: u8,
    eligible: bool,
}

mod classify;
mod lexer;
mod prompt;
mod rules;

#[cfg(test)]
mod tests;

pub use classify::keyword_matches;
