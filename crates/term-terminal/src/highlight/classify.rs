//! Token classification: walks the lexer tokens in gpui rule order
//! and emits keyword matches (see `super` module docs).

use std::ops::Range;

use term_theme::KeywordKind;

use crate::engine::TerminalCell;

use super::lexer::{Tok, TokKind, is_path_char, lex, next_char, prev_char};
use super::prompt::prompt_range;
use super::rules::{
    MONTHS, all_digits, keyword_kind, option_prefix_len, parse_date, parse_ipv4,
    parse_ipv6, parse_long_clock, parse_mac, parse_number, parse_permission,
    parse_short_clock, parse_time_chunk, parse_uuid,
};
use super::{ColInfo, KeywordMatch};

/// Record a match if its byte range is unclaimed and sits on eligible
/// cells with exact grapheme alignment. The range is claimed even when
/// the match is then discarded, mirroring gpui's shielding order.
fn emit(
    out: &mut Vec<KeywordMatch>,
    taken: &mut [bool],
    cols: &[ColInfo],
    range: Range<usize>,
    kind: KeywordKind,
) -> bool {
    if range.is_empty() || range.end > taken.len() {
        return false;
    }
    if taken[range.clone()].iter().any(|claimed| *claimed) {
        return false;
    }
    taken[range.clone()].fill(true);
    let Some(first) = cols.iter().find(|c| c.start == range.start) else {
        return false;
    };
    let Some(last) = cols.iter().find(|c| c.end == range.end) else {
        return false;
    };
    let end_col = last.col.saturating_add(u16::from(last.width));
    if cols
        .iter()
        .filter(|c| c.col >= first.col && c.col < end_col)
        .any(|c| !c.eligible)
    {
        return false;
    }
    out.push(KeywordMatch {
        start_col: first.col,
        end_col,
        kind,
    });
    true
}

fn claim(taken: &mut [bool], range: Range<usize>) {
    if !range.is_empty() && range.end <= taken.len() {
        taken[range].fill(true);
    }
}

/// Match keywords in one row. `eligible[i]` says whether cell `i` may be
/// recoloured; matches touching an ineligible cell are discarded.
#[must_use]
pub fn keyword_matches(text: &str, cells: &[TerminalCell], eligible: &[bool]) -> Vec<KeywordMatch> {
    // Remote output is untrusted. Extremely large rows remain unmodified
    // rather than allowing unbounded work or allocations.
    if text.len() > 16 * 1024 || cells.len() > 4096 {
        return Vec::new();
    }
    let mut cols: Vec<ColInfo> = Vec::with_capacity(cells.len());
    let mut offset = 0usize;
    for (index, cell) in cells.iter().enumerate() {
        if cell.spacer {
            continue;
        }
        let start = offset;
        offset += cell.text.len();
        cols.push(ColInfo {
            col: cell.column,
            start,
            end: offset,
            width: cell.width.max(1),
            eligible: eligible.get(index).copied().unwrap_or(false),
        });
    }

    let tokens = lex(text);
    let prompt = prompt_range(text);
    let mut taken = vec![false; text.len()];
    let mut out: Vec<KeywordMatch> = Vec::new();

    let tok_at = |index: usize| tokens.get(index);
    let gap_is_single_space = |left: &Tok, right: &Tok| &text[left.end..right.start] == " ";

    let mut i = 0usize;
    while i < tokens.len() {
        let tok = tokens[i];
        let tok_text = &text[tok.start..tok.end];
        match tok.kind {
            TokKind::Bracket => {
                emit(&mut out, &mut taken, &cols, tok.start..tok.end, KeywordKind::Bracket);
            }
            TokKind::Str(true) => {
                let before_ok = prev_char(text, tok.start)
                    .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                let after_ok = next_char(text, tok.end)
                    .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                if before_ok && after_ok {
                    emit(&mut out, &mut taken, &cols, tok.start..tok.end, KeywordKind::String);
                }
            }
            TokKind::Str(false) => {
                emit(&mut out, &mut taken, &cols, tok.start..tok.end, KeywordKind::String);
            }
            TokKind::Punct => {
                if prompt.as_ref() == Some(&(tok.start..tok.end)) {
                    emit(&mut out, &mut taken, &cols, tok.start..tok.end, KeywordKind::Prompt);
                }
            }
            TokKind::Chunk => {
                if let Some(range) = &prompt
                    && tok.start <= range.start
                    && range.end <= tok.end
                {
                    emit(&mut out, &mut taken, &cols, range.clone(), KeywordKind::Prompt);
                }
                // Trim trailing `.`/`,` for classification attempts
                // (gpui's `\b` boundaries leave them unmatched).
                let mut core_end = tok.end;
                while core_end > tok.start
                    && matches!(prev_char(text, core_end), Some('.' | ','))
                    && core_end - 1 >= tok.start
                    && text.is_char_boundary(core_end - 1)
                {
                    core_end -= 1;
                }
                let before = prev_char(text, tok.start);
                let after = next_char(text, tok.end);

                // URL shielding: scheme://… (scheme from gpui's list).
                let mut shielded = false;
                if let Some(scheme_rel) = tok_text.find("://") {
                    let scheme_at = tok.start + scheme_rel;
                    let mut scheme_start = scheme_at;
                    while scheme_start > tok.start {
                        let prev = prev_char(text, scheme_start).expect("in chunk");
                        if !prev.is_ascii_alphabetic() {
                            break;
                        }
                        scheme_start -= prev.len_utf8();
                    }
                    let scheme = &text[scheme_start..scheme_at];
                    const SCHEMES: &[&str] =
                        &["http", "https", "ftp", "sftp", "ssh", "ws", "wss", "file"];
                    if SCHEMES
                        .iter()
                        .any(|candidate| scheme.eq_ignore_ascii_case(candidate))
                    {
                        let mut end = tok.end;
                        while end > scheme_start {
                            let last = prev_char(text, end).expect("in chunk");
                            if !matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '"')
                            {
                                break;
                            }
                            end -= last.len_utf8();
                        }
                        claim(&mut taken, scheme_start..end);
                        shielded = true;
                    }
                }

                // Path shielding: /abs, ~/…, ./…, ../… runs.
                let mut effective_end = core_end;
                if !shielded {
                    let blocked_before = |pos: usize| {
                        prev_char(text, pos).is_some_and(|c| {
                            c.is_alphanumeric() || matches!(c, '_' | '.' | '~' | '/' | '-')
                        })
                    };
                    let mut shield_start: Option<usize> = None;
                    let mut pos = tok.start;
                    while pos < tok.end {
                        let c = text[pos..].chars().next().expect("char boundary");
                        let candidate = if c == '/' {
                            !blocked_before(pos)
                                && next_char(text, pos + 1).is_some_and(is_path_char)
                        } else if c == '~' {
                            text[pos..].starts_with("~/")
                                && next_char(text, pos + 2).is_some_and(is_path_char)
                                && !blocked_before(pos)
                        } else if c == '.' {
                            (text[pos..].starts_with("./")
                                || text[pos..].starts_with("../"))
                                && !blocked_before(pos)
                        } else {
                            false
                        };
                        if candidate {
                            shield_start = Some(pos);
                            break;
                        }
                        pos += c.len_utf8();
                    }
                    if let Some(start) = shield_start {
                        let mut end = start;
                        while end < tok.end {
                            let c = text[end..].chars().next().expect("char boundary");
                            if !is_path_char(c) {
                                break;
                            }
                            end += c.len_utf8();
                        }
                        claim(&mut taken, start..end);
                        effective_end = start;
                        shielded = start == tok.start;
                    }
                }

                if !shielded && effective_end > tok.start {
                    let core = &text[tok.start..effective_end];
                    let emitted_before = out.len();

                    // Permission strings need whitespace boundaries.
                    let boundary_ok = before.is_none_or(|c| c.is_whitespace())
                        && after.is_none_or(|c| c.is_whitespace());
                    if boundary_ok && parse_permission(core) {
                        emit(&mut out, &mut taken, &cols, tok.start..effective_end, KeywordKind::Permission);
                    }

                    // Options: `--name`/`-n` segments split on `=`.
                    let mut seg_start = tok.start;
                    loop {
                        let seg_end = text[seg_start..effective_end]
                            .find('=')
                            .map_or(effective_end, |rel| seg_start + rel);
                        let segment = &text[seg_start..seg_end];
                        if let Some(len) = option_prefix_len(segment) {
                            let seg_before = prev_char(text, seg_start);
                            if seg_before.is_none_or(|c| {
                                c.is_whitespace() || matches!(c, '\'' | '"' | '=')
                            }) {
                                emit(
                                    &mut out,
                                    &mut taken,
                                    &cols,
                                    seg_start..seg_start + len,
                                    KeywordKind::Option,
                                );
                            }
                        }
                        if seg_end >= effective_end {
                            break;
                        }
                        seg_start = seg_end + 1;
                    }

                    if core.len() == 36 && parse_uuid(core) {
                        emit(&mut out, &mut taken, &cols, tok.start..effective_end, KeywordKind::Uuid);
                    }

                    // Date + space + time as two chunks.
                    let mut consumed_next = false;
                    if parse_date(core)
                        && let Some(next) = tok_at(i + 1)
                        && next.kind == TokKind::Chunk
                        && gap_is_single_space(&tok, next)
                        && parse_long_clock(&text[next.start..next.end], true)
                    {
                        emit(&mut out, &mut taken, &cols, tok.start..next.end, KeywordKind::Time);
                        i += 1; // skip the time chunk as well (loop adds one more)
                        consumed_next = true;
                    } else if parse_time_chunk(core) {
                        let short_guard = !(before.is_some_and(|c| c.is_alphanumeric() || c == ':')
                            || after.is_some_and(|c| c.is_alphanumeric() || c == ':'));
                        if short_guard || !parse_short_clock(core) {
                            emit(&mut out, &mut taken, &cols, tok.start..effective_end, KeywordKind::Time);
                        }
                    }

                    // Month-name dates: `Jan 12`, `Jan 12 15:30`, `Jan 12 2024`.
                    if !consumed_next && MONTHS.contains(&core) {
                        let day = tok_at(i + 1).filter(|next| {
                            next.kind == TokKind::Chunk
                                && gap_is_single_space(&tok, next)
                                && (1..=2).contains(&text[next.start..next.end].len())
                                && all_digits(&text[next.start..next.end])
                        });
                        if let Some(day) = day {
                            let mut end = day.end;
                            let mut extra = 0usize;
                            if let Some(third) = tok_at(i + 2).filter(|next| {
                                next.kind == TokKind::Chunk && gap_is_single_space(day, next)
                            }) {
                                let third_text = &text[third.start..third.end];
                                if parse_long_clock(third_text, true)
                                    || (third_text.len() == 4 && all_digits(third_text))
                                {
                                    end = third.end;
                                    extra = 1;
                                }
                            }
                            emit(&mut out, &mut taken, &cols, tok.start..end, KeywordKind::Time);
                            i += 1 + extra;
                            consumed_next = true;
                        }
                    }

                    // Addresses (whole chunk).
                    if !consumed_next {
                        let is_address = parse_mac(core)
                            || (core.contains('.') && parse_ipv4(core))
                            || (core.contains(':') && parse_ipv6(core));
                        if is_address {
                            let guard_ok = !(before.is_some_and(|c| {
                                c.is_alphanumeric() || matches!(c, '_' | ':')
                            }) || after.is_some_and(|c| {
                                c.is_alphanumeric() || matches!(c, '_' | ':')
                            }));
                            if guard_ok {
                                emit(&mut out, &mut taken, &cols, tok.start..effective_end, KeywordKind::Address);
                            }
                        }
                    }

                    // Keyword phrases spanning chunks (single-space gaps).
                    if !consumed_next {
                        let word = core;
                        let phrase = |words: &[&str]| -> Option<usize> {
                            // Returns the last consumed token index (relative).
                            let mut index = i;
                            for expected in words {
                                let next = tok_at(index + 1)?;
                                if next.kind != TokKind::Chunk
                                    || !text[next.start..next.end]
                                        .trim_end_matches(|c| c == '.' || c == ',')
                                        .eq_ignore_ascii_case(expected)
                                    || (index > i
                                        && &text[tokens[index].end..next.start] != " ")
                                    || (index == i && !gap_is_single_space(&tok, next))
                                {
                                    return None;
                                }
                                index += 1;
                            }
                            Some(index)
                        };
                        let multi: Option<(KeywordKind, usize)> = if word.eq_ignore_ascii_case("not") {
                            phrase(&["found"]).map(|last| (KeywordKind::Error, last))
                        } else if word.eq_ignore_ascii_case("no") {
                            phrase(&["such", "file"]).map(|last| {
                                let mut end = last;
                                if let Some(or_end) = phrase(&["such", "file", "or", "directory"]) {
                                    end = or_end;
                                }
                                (KeywordKind::Error, end)
                            })
                        } else if word.eq_ignore_ascii_case("segmentation") {
                            phrase(&["fault"]).map(|last| (KeywordKind::Error, last))
                        } else if word.eq_ignore_ascii_case("core") {
                            phrase(&["dumped"]).map(|last| (KeywordKind::Error, last))
                        } else if word.eq_ignore_ascii_case("timed") {
                            phrase(&["out"]).map(|last| (KeywordKind::Error, last))
                        } else if word.eq_ignore_ascii_case("shut") {
                            phrase(&["down"]).map(|last| (KeywordKind::Stopped, last))
                        } else {
                            None
                        };
                        if let Some((kind, last)) = multi {
                            emit(&mut out, &mut taken, &cols, tok.start..tokens[last].end, kind);
                            i = last;
                            consumed_next = true;
                        }
                    }

                    // Keyword words: whole chunk first, then word runs
                    // inside the chunk (e.g. `ERROR:` or `a=error`).
                    if !consumed_next && out.len() == emitted_before {
                        if let Some(kind) = keyword_kind(core) {
                            emit(&mut out, &mut taken, &cols, tok.start..effective_end, kind);
                        } else {
                            let mut run_start: Option<usize> = None;
                            let mut pos = tok.start;
                            while pos <= effective_end {
                                let word_char = pos < effective_end && {
                                    let c = text[pos..].chars().next().expect("char boundary");
                                    c.is_alphanumeric() || c == '_'
                                };
                                if word_char && run_start.is_none() {
                                    run_start = Some(pos);
                                }
                                if !word_char {
                                    if let Some(start) = run_start.take()
                                        && let Some(kind) = keyword_kind(&text[start..pos])
                                    {
                                        emit(&mut out, &mut taken, &cols, start..pos, kind);
                                    }
                                }
                                if pos >= effective_end {
                                    break;
                                }
                                pos += text[pos..].chars().next().expect("char boundary").len_utf8();
                            }
                        }
                    }

                    // Numbers (whole chunk; gpui's `\b` guards via the
                    // preceding character).
                    if !consumed_next
                        && parse_number(core)
                        && before.is_none_or(|c| !c.is_alphanumeric() && c != '_')
                    {
                        emit(&mut out, &mut taken, &cols, tok.start..effective_end, KeywordKind::Number);
                    }

                    // A lone dash between spaces is a Bracket token.
                    if core == "-"
                        && before.is_some_and(|c| c.is_whitespace())
                        && after == Some(' ')
                    {
                        emit(&mut out, &mut taken, &cols, tok.start..tok.end, KeywordKind::Bracket);
                    }
                }
            }
        }
        i += 1;
    }

    out.sort_by_key(|m| m.start_col);
    out
}

