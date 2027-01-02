//! Row-text lexer: one pass over the line producing chunk / string /
//! bracket / punctuation tokens (see `super` module docs).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TokKind {
    /// Run of token characters (word-ish run; may contain `/`, `:`, `-`…).
    Chunk,
    /// Quoted string; the flag marks single-quoted strings.
    Str(bool),
    /// One of `[]{}()`.
    Bracket,
    /// Any other single non-whitespace character.
    Punct,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tok {
    pub(super) start: usize,
    pub(super) end: usize,
    pub(super) kind: TokKind,
}

pub(super) fn is_chunk_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c,
            '_' | '.' | '@' | '%' | '+' | '=' | ',' | ':' | '/' | '~' | '-'
        )
}

pub(super) fn is_path_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(
            c,
            '_' | '.' | '@' | '%' | '+' | '=' | ',' | '~' | '/' | '-'
        )
}

pub(super) fn prev_char(text: &str, pos: usize) -> Option<char> {
    text[..pos].chars().next_back()
}

pub(super) fn next_char(text: &str, pos: usize) -> Option<char> {
    text[pos..].chars().next()
}

/// Lex the row text into tokens in one pass.
pub(super) fn lex(text: &str) -> Vec<Tok> {
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < text.len() {
        let c = text[i..].chars().next().expect("char boundary");
        let clen = c.len_utf8();
        if c.is_whitespace() {
            i += clen;
            continue;
        }
        if c == '"' || c == '\'' {
            if let Some(end) = scan_quoted(text, i, c) {
                tokens.push(Tok {
                    start: i,
                    end,
                    kind: TokKind::Str(c == '\''),
                });
                i = end;
                continue;
            }
            tokens.push(Tok {
                start: i,
                end: i + clen,
                kind: TokKind::Punct,
            });
            i += clen;
            continue;
        }
        if matches!(c, '[' | ']' | '{' | '}' | '(' | ')') {
            tokens.push(Tok {
                start: i,
                end: i + clen,
                kind: TokKind::Bracket,
            });
            i += clen;
            continue;
        }
        if is_chunk_char(c) {
            let start = i;
            while i < text.len() {
                let ch = text[i..].chars().next().expect("char boundary");
                if !is_chunk_char(ch) {
                    break;
                }
                i += ch.len_utf8();
            }
            tokens.push(Tok {
                start,
                end: i,
                kind: TokKind::Chunk,
            });
            continue;
        }
        tokens.push(Tok {
            start: i,
            end: i + clen,
            kind: TokKind::Punct,
        });
        i += clen;
    }
    tokens
}

/// Scan a quoted string starting at byte `start` (the opening quote).
/// Returns the byte end just past the closing quote. Mirrors the gpui
/// regexes: double-quoted content up to 240 chars on one line;
/// single-quoted must start with a non-space, non-quote char, must not
/// be preceded by a word char (apostrophes don't open strings), and may
/// span spaces but not lines, up to 241 chars of content.
fn scan_quoted(text: &str, start: usize, quote: char) -> Option<usize> {
    let single = quote == '\'';
    if single
        && prev_char(text, start)
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return None;
    }
    let mut i = start + quote.len_utf8();
    let mut content_chars = 0usize;
    let mut first = true;
    while i < text.len() {
        let c = text[i..].chars().next().expect("char boundary");
        if c == quote {
            let limit = if single { 241 } else { 240 };
            if content_chars > limit {
                return None;
            }
            if single && content_chars == 0 {
                return None;
            }
            return Some(i + c.len_utf8());
        }
        if c == '\n' {
            return None;
        }
        if single && first && c.is_whitespace() {
            return None;
        }
        first = false;
        content_chars += 1;
        if content_chars > 241 {
            return None;
        }
        i += c.len_utf8();
    }
    None
}

