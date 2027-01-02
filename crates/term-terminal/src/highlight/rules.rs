//! Per-chunk classification primitives: times/dates, addresses,
//! UUIDs, permission strings, options, numbers and keyword words.

use term_theme::KeywordKind;

pub(super) fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn digits_value(s: &str) -> Option<u32> {
    all_digits(s).then(|| s.parse().ok()).flatten()
}

/// `HH:MM` with range validation (the short-time rule).
pub(super) fn parse_short_clock(s: &str) -> bool {
    let Some((hour, minute)) = s.split_once(':') else {
        return false;
    };
    matches!(digits_value(hour), Some(value) if value <= 23 && hour.len() <= 2)
        && matches!(digits_value(minute), Some(value) if value <= 59 && minute.len() == 2)
}

/// `HH:MM:SS[.frac]` without range validation (the long-time rule),
/// or `HH:MM` when `seconds_optional` (ISO datetime tail).
pub(super) fn parse_long_clock(s: &str, seconds_optional: bool) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    match parts.as_slice() {
        [hour, minute] => {
            seconds_optional
                && hour.len() <= 2
                && all_digits(hour)
                && minute.len() == 2
                && all_digits(minute)
        }
        [hour, minute, second] => {
            if !(hour.len() <= 2
                && all_digits(hour)
                && minute.len() == 2
                && all_digits(minute))
            {
                return false;
            }
            let (whole, fraction_ok) = match second.find(|c| c == '.' || c == ',') {
                Some(index) => {
                    let fraction = &second[index + 1..];
                    (&second[..index], !fraction.is_empty() && all_digits(fraction))
                }
                None => (*second, true),
            };
            fraction_ok && whole.len() == 2 && all_digits(whole)
        }
        _ => false,
    }
}

pub(super) fn parse_date(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    matches!(parts.as_slice(), [year, month, day]
        if year.len() == 4 && all_digits(year)
            && month.len() == 2 && all_digits(month)
            && day.len() == 2 && all_digits(day))
}

/// ISO datetime as one chunk: `YYYY-MM-DD[T ]HH:MM[:SS[.frac]][Z|±HH:MM]`
/// (the space form is two chunks; the caller handles that join).
pub(super) fn parse_datetime(s: &str) -> bool {
    let Some((date, time)) = s.split_once('T') else {
        return false;
    };
    if !parse_date(date) {
        return false;
    }
    let time = time.strip_suffix('Z').unwrap_or(time);
    let time = match time.find(['+', '-']) {
        // A '+'/'-' after the clock starts a zone offset: ±HH:MM or ±HHMM.
        Some(index) if index > 0 => {
            let zone = &time[index + 1..];
            let zone_ok = (zone.len() == 5
                && zone.as_bytes().get(2) == Some(&b':')
                && all_digits(&zone[..2])
                && all_digits(&zone[3..]))
                || (zone.len() == 4 && all_digits(zone));
            if !zone_ok {
                return false;
            }
            &time[..index]
        }
        _ => time,
    };
    parse_long_clock(time, true)
}

pub(super) fn parse_time_chunk(s: &str) -> bool {
    parse_long_clock(s, false) || parse_short_clock(s) || parse_date(s) || parse_datetime(s)
}

pub(super) fn is_hex_group(s: &str) -> bool {
    !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn parse_ipv6(s: &str) -> bool {
    if s == "::1" {
        return true;
    }
    if let Some((left, right)) = s.split_once("::") {
        if right.contains("::") {
            return false;
        }
        let count = |part: &str| {
            if part.is_empty() {
                0
            } else {
                part.split(':').count()
            }
        };
        let (left_count, right_count) = (count(left), count(right));
        let groups_ok = [left, right]
            .iter()
            .all(|part| part.is_empty() || part.split(':').all(is_hex_group));
        groups_ok && left_count + right_count >= 1 && left_count + right_count <= 7
    } else {
        let parts: Vec<&str> = s.split(':').collect();
        parts.len() == 8 && parts.iter().all(|part| is_hex_group(part))
    }
}

pub(super) fn parse_ipv4(s: &str) -> bool {
    let mut core = s;
    if let Some((head, port)) = core.rsplit_once(':') {
        if port.len() <= 5 && all_digits(port) {
            core = head;
        }
    }
    if let Some((head, prefix)) = core.rsplit_once('/') {
        if prefix.len() <= 2 && all_digits(prefix) {
            core = head;
        } else {
            return false;
        }
    }
    let parts: Vec<&str> = core.split('.').collect();
    matches!(parts.as_slice(), [a, b, c, d]
        if [a, b, c, d].iter().all(|part| {
            part.len() <= 3 && matches!(digits_value(part), Some(value) if value <= 255)
        }))
}

pub(super) fn parse_mac(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 17
        && [2usize, 5, 8, 11, 14]
            .iter()
            .all(|&i| bytes[i] == b':' || bytes[i] == b'-')
        && bytes
            .iter()
            .enumerate()
            .filter(|(index, _)| ![2usize, 5, 8, 11, 14].contains(index))
            .all(|(_, byte)| byte.is_ascii_hexdigit())
}

pub(super) fn parse_uuid(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 36
        && [8usize, 13, 18, 23].iter().all(|&i| bytes[i] == b'-')
        && bytes
            .iter()
            .enumerate()
            .filter(|(index, _)| ![8usize, 13, 18, 23].contains(index))
            .all(|(_, byte)| byte.is_ascii_hexdigit())
}

pub(super) fn parse_permission(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    if !(chars.len() == 10 || chars.len() == 11) {
        return false;
    }
    let in_set = |index: usize, set: &str| set.contains(chars[index]);
    in_set(0, "-dlcbps")
        && in_set(1, "-r")
        && in_set(2, "-w")
        && in_set(3, "xsS-")
        && in_set(4, "-r")
        && in_set(5, "-w")
        && in_set(6, "xsS-")
        && in_set(7, "-r")
        && in_set(8, "-w")
        && in_set(9, "xtT-")
        && (chars.len() == 10 || in_set(10, ".+@"))
}

/// Length of the `--name` / `-n` prefix of an option segment, if any.
pub(super) fn option_prefix_len(segment: &str) -> Option<usize> {
    let mut index = 1;
    if !segment.starts_with('-') {
        return None;
    }
    if segment[1..].starts_with('-') {
        index += 1;
    }
    let first = segment[index..].chars().next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    index += first.len_utf8();
    while index < segment.len() {
        let c = segment[index..].chars().next()?;
        if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            break;
        }
        index += c.len_utf8();
    }
    Some(index)
}

pub(super) fn parse_number(s: &str) -> bool {
    if s.len() > 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        return s[2..].bytes().all(|b| b.is_ascii_hexdigit());
    }
    let suffix_at = s
        .char_indices()
        .find(|(_, c)| c.is_alphabetic() || *c == '%')
        .map(|(index, _)| index)
        .unwrap_or(s.len());
    let (numeric, suffix) = s.split_at(suffix_at);
    if numeric.is_empty()
        || !numeric
            .split('.')
            .all(|part| !part.is_empty() && all_digits(part))
    {
        return false;
    }
    suffix.is_empty()
        || matches!(
            suffix,
            "%" | "B" | "s" | "ms" | "us" | "µs" | "ns" | "k" | "K" | "M" | "G" | "T" | "P" | "KB"
                | "MB" | "GB" | "TB" | "PB" | "Ki" | "Mi" | "Gi" | "Ti" | "Pi" | "KiB" | "MiB"
                | "GiB" | "TiB" | "PiB"
        )
}

const ERROR_WORDS: &[&str] = &[
    "errors", "error", "err", "failed", "failure", "failures", "fail", "fails", "fatal",
    "panic", "panicked", "panics", "critical", "crit", "emerg", "alert", "denied", "refused",
    "forbidden", "unauthorized", "exception", "traceback", "aborted", "abort", "unreachable",
    "invalid", "cannot", "can't", "unable", "killed", "timed", "timeout", "core",
];
const WARNING_WORDS: &[&str] = &[
    "warn", "warning", "warnings", "deprecated", "caution", "retry", "retrying", "skipped",
    "skipping", "degraded",
];
const SUCCESS_WORDS: &[&str] = &[
    "ok", "okay", "success", "successful", "successfully", "succeeded", "passed", "done",
    "complete", "completed",
];
const STOPPED_WORDS: &[&str] = &[
    "closed", "stopped", "terminated", "exited", "disconnected", "shutdown",
];
const INFO_WORDS: &[&str] = &["info", "notice"];
const DEBUG_WORDS: &[&str] = &["debug", "trace", "verbose"];

pub(super) fn keyword_kind(word: &str) -> Option<KeywordKind> {
    let lists: [(&[&str], KeywordKind); 6] = [
        (ERROR_WORDS, KeywordKind::Error),
        (WARNING_WORDS, KeywordKind::Warning),
        (SUCCESS_WORDS, KeywordKind::Success),
        (STOPPED_WORDS, KeywordKind::Stopped),
        (INFO_WORDS, KeywordKind::Info),
        (DEBUG_WORDS, KeywordKind::Debug),
    ];
    lists
        .iter()
        .find(|(words, _)| words.iter().any(|candidate| word.eq_ignore_ascii_case(candidate)))
        .map(|(_, kind)| *kind)
}

pub(super) const MONTHS: &[&str] = &[
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

