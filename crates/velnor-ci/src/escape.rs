// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;

#[must_use]
pub fn inert(text: &str) -> String {
    escape(text, false).replace(':', "%3A")
}

#[must_use]
pub fn redact_inert(text: &str, secrets: &[&str], limit: usize) -> String {
    let mut ordered: Vec<&str> = secrets.iter().copied().filter(|s| !s.is_empty()).collect();
    ordered.sort_by_key(|s| std::cmp::Reverse(s.len()));
    let mut redacted = text.to_owned();
    for &secret in &ordered {
        redacted = redacted.replace(secret, "***");
    }
    let mut printable: String = redacted.chars().filter(|c| !c.is_control()).collect();
    for &secret in &ordered {
        printable = printable.replace(secret, "***");
    }
    let mut end = printable.len().min(limit);
    while !printable.is_char_boundary(end) {
        end -= 1;
    }
    inert(&printable[..end])
}

#[must_use]
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

#[must_use]
pub fn escape(text: &str, property: bool) -> String {
    text.chars()
        .map(|c| match c {
            '%' => "%25".to_owned(),
            '\r' => "%0D".to_owned(),
            '\n' => "%0A".to_owned(),
            ':' if property => "%3A".to_owned(),
            ',' if property => "%2C".to_owned(),
            odd if odd.is_control() || (odd.is_whitespace() && odd != ' ') => {
                format!("%{:02X}", u32::from(odd))
            }
            other => other.to_string(),
        })
        .collect::<String>()
        .replace("##[", "#%23[")
}

#[must_use]
pub fn stderr_line(message: &str) -> String {
    format!("velnor-ci: {}", escape(message, false))
}

#[must_use]
pub fn command_line(name: &str, message: &str) -> String {
    format!("::{name}::{}\n", escape(message, false))
}

#[must_use]
pub fn escape_property(text: &str) -> String {
    escape(text, true)
}

pub fn file_value(value: &str) -> Result<&str, CiError> {
    if value.contains(['\r', '\n']) {
        return Err(CiError::new(
            "a value for GITHUB_OUTPUT, GITHUB_ENV or GITHUB_PATH holds a line break; refused",
        ));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::{escape_property, file_value};

    #[test]
    fn property_value_also_encodes_separators() {
        assert_eq!(escape_property("a:b,c\n"), "a%3Ab%2Cc%0A");
    }

    #[test]
    fn file_value_refuses_a_line_break_that_would_add_a_key() {
        assert_eq!(file_value("/runner/temp").ok(), Some("/runner/temp"));
        assert!(file_value("x\nowner=evil").is_err());
        assert!(file_value("x\rowner=evil").is_err());
    }

    #[test]
    fn redact_inert_masks_secret_split_by_control_chars() {
        let masked = super::redact_inert(
            "state `ghs_split\u{0007}_token` invalid",
            &["ghs_split_token"],
            500,
        );
        assert!(!masked.contains("ghs_split_token"), "{masked}");
        assert!(masked.contains("***"), "{masked}");
    }
}
