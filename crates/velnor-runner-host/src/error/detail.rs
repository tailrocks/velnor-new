// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const ERROR_DETAIL_BYTES: u8 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ErrorDetail {
    text: [u8; ERROR_DETAIL_BYTES as usize],
    len: u8,
}

impl ErrorDetail {
    #[must_use]
    pub fn from_path(path: &std::path::Path) -> Self {
        let mut rendered = String::from("\"");
        let mut truncated = false;
        for chunk in path.as_os_str().as_encoded_bytes().utf8_chunks() {
            for character in chunk.valid().chars() {
                if !push_path_token(&mut rendered, &escape_path_character(character)) {
                    truncated = true;
                    break;
                }
            }
            if truncated {
                break;
            }
            for byte in chunk.invalid() {
                if !push_path_token(&mut rendered, &format!("\\x{{{byte:02x}}}")) {
                    truncated = true;
                    break;
                }
            }
            if truncated {
                break;
            }
        }
        if truncated {
            rendered.push('…');
        }
        rendered.push('"');
        Self::from_rendered_path(&rendered)
    }

    fn from_rendered_path(rendered: &str) -> Self {
        let mut text = [0_u8; ERROR_DETAIL_BYTES as usize];
        let len = u8::try_from(rendered.len()).unwrap_or(ERROR_DETAIL_BYTES);
        text[..rendered.len()].copy_from_slice(rendered.as_bytes());
        Self { text, len }
    }

    #[must_use]
    pub fn from_bytes(raw: &[u8]) -> Self {
        let mut text = [0_u8; ERROR_DETAIL_BYTES as usize];
        let mut len = 0_u8;
        let mut bytes = raw.iter().copied().peekable();
        let mut gap = false;
        while let Some(byte) = bytes.next() {
            if len == ERROR_DETAIL_BYTES {
                break;
            }
            if byte == 0x1b && bytes.peek() == Some(&b'[') {
                bytes.next();
                for next in bytes.by_ref() {
                    if (0x40..=0x7e).contains(&next) {
                        break;
                    }
                }
                continue;
            }
            if byte == b'\r' || byte == b'\n' {
                gap = len > 0;
                continue;
            }
            if !(byte.is_ascii_graphic() || byte == b' ') {
                continue;
            }
            if gap {
                text[usize::from(len)] = b' ';
                len += 1;
                gap = false;
                if len == ERROR_DETAIL_BYTES {
                    break;
                }
            }
            text[usize::from(len)] = byte;
            len += 1;
        }
        Self { text, len }
    }
}

fn push_path_token(rendered: &mut String, token: &str) -> bool {
    if rendered.len() + token.len() + '…'.len_utf8() + 1 > usize::from(ERROR_DETAIL_BYTES) {
        return false;
    }
    rendered.push_str(token);
    true
}

fn escape_path_character(character: char) -> String {
    match character {
        '"' => String::from("\\\""),
        '\\' => String::from("\\\\"),
        _ => character.escape_debug().collect(),
    }
}

impl std::fmt::Display for ErrorDetail {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&String::from_utf8_lossy(
            &self.text[..usize::from(self.len)],
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::ffi::OsStrExt;

    use super::ErrorDetail;

    fn rendered(bytes: &[u8]) -> String {
        ErrorDetail::from_path(std::path::Path::new(std::ffi::OsStr::from_bytes(bytes))).to_string()
    }

    #[test]
    fn path_keeps_printable_unicode() {
        assert_eq!(
            rendered("/Users/André/store".as_bytes()),
            "\"/Users/André/store\""
        );
    }

    #[test]
    fn path_escapes_format_and_control_characters() {
        assert_eq!(
            rendered("a\u{202e}b\u{200b}c\u{0001}d".as_bytes()),
            "\"a\\u{202e}b\\u{200b}c\\u{1}d\""
        );
    }

    #[test]
    fn path_escapes_non_utf8_bytes() {
        assert_eq!(rendered(b"a\xffb"), "\"a\\x{ff}b\"");
    }

    #[test]
    fn path_quotes_empty_and_boundary_spaces() {
        assert_eq!(rendered(b""), "\"\"");
        assert_eq!(rendered(b" a "), "\" a \"");
    }

    #[test]
    fn long_path_truncates_without_breaking_escape() {
        let path = format!("{}{}tail", "a".repeat(55), '\u{202e}');
        let rendered = rendered(path.as_bytes());
        assert!(rendered.ends_with("…\""), "{rendered}");
        assert!(rendered.len() <= 64, "{rendered}");
        assert!(
            rendered.ends_with(&format!("{}…\"", "a".repeat(55))),
            "{rendered}"
        );
    }
}
