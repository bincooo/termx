//! Shell prompt detection at the start of a row.

use std::ops::Range;

use super::lexer::next_char;

/// Prompt terminator detection at the very start of the row, ported
/// from the gpui regexes. Returns the byte range of the terminator
/// character only (the capture group gpui colours).
pub(super) fn prompt_range(text: &str) -> Option<Range<usize>> {
    let mut chars = text.char_indices();
    let (_, first) = chars.next()?;
    if matches!(first, '$' | '❯' | '➜' | 'λ') {
        let after = next_char(text, first.len_utf8());
        if after.is_none() || after == Some(' ') {
            return Some(0..first.len_utf8());
        }
        return None;
    }
    // Find the first prompt terminator followed by space/EOL and check
    // that the prefix before it looks like a shell prompt.
    for (start, c) in text.char_indices() {
        if matches!(c, '$' | '#' | '%' | '>') && start > 0 {
            let end = start + c.len_utf8();
            let after = next_char(text, end);
            if (after.is_none() || after == Some(' '))
                && prompt_prefix_ok(&text[..start])
            {
                return Some(start..end);
            }
        }
    }
    None
}

fn prompt_prefix_ok(prefix: &str) -> bool {
    // Optional `(group) ` prefix (virtualenv-style), then a main form.
    let rest = match prefix.strip_prefix('(') {
        Some(after) => match after.find(") ") {
            Some(close) if !after[..close].contains(')') => &after[close + 2..],
            _ => prefix,
        },
        None => prefix,
    };
    if rest.is_empty() {
        return false;
    }
    // `[host:path]` bracket form, optionally followed by one space.
    if let Some(after) = rest.strip_prefix('[') {
        return after.contains(']') && after.split(']').next().is_some_and(|inner| {
            !inner.is_empty() && inner.len() <= 120
        });
    }
    // PowerShell: `PS C:\...`
    if let Some(after) = rest.strip_prefix("PS ") {
        let b = after.as_bytes();
        return b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    }
    // Windows drive path: `C:\...`
    let b = rest.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        return true;
    }
    // user@host form, with optional `:path` / ` suffix` tail that holds
    // no further whitespace or prompt characters.
    if let Some(at) = rest.find('@') {
        let user = &rest[..at];
        let tail = &rest[at + 1..];
        let user_ok = !user.is_empty()
            && user
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '%'));
        let host_len = tail
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-')))
            .unwrap_or(tail.len());
        let host_ok = host_len > 0;
        let extra = &tail[host_len..];
        let extra_ok = extra.is_empty()
            || ((extra.starts_with(':') || extra.starts_with(' '))
                && !extra[1..]
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '$' | '#' | '%' | '>')));
        if user_ok && host_ok && extra_ok {
            return true;
        }
    }
    // Virtualenv-style name: [\w.]+-\d[\w.]*
    let mut chars = rest.char_indices().peekable();
    let mut first_dash: Option<usize> = None;
    while let Some((index, c)) = chars.next() {
        if c == '-' {
            first_dash = Some(index);
            break;
        }
        if !(c.is_alphanumeric() || c == '_' || c == '.') {
            return false;
        }
    }
    let Some(dash) = first_dash else {
        return false;
    };
    let after = &rest[dash + 1..];
    let mut after_chars = after.chars();
    matches!(after_chars.next(), Some(c) if c.is_ascii_digit())
        && after_chars.all(|c| c.is_alphanumeric() || c == '_' || c == '.')
}

