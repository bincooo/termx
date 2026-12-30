//! Password masking for form fields.
/// Mask character rendered in password fields and used for caret/hit testing.
/// Keep this a single-byte character so masked offsets stay simple.
pub const PASSWORD_MASK: char = '*';

/// Masked display text for a password value.
#[must_use]
pub fn masked_text(value: &str) -> String {
    PASSWORD_MASK.to_string().repeat(value.chars().count())
}

/// Byte offset of `byte` in the masked display text for `value`.
#[must_use]
pub fn masked_offset(value: &str, byte: usize) -> usize {
    value[..byte].chars().count() * PASSWORD_MASK.len_utf8()
}
