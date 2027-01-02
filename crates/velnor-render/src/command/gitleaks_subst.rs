// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

fn scan_substitution_end(bytes: &[u8], start: usize) -> (usize, bool) {
    let mut depth = 1usize;
    let mut index = start;
    let mut quote: Option<u8> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if quote == Some(b'\'') {
            if byte == b'\'' {
                quote = None;
            }
            index += 1;
            continue;
        }
        if byte == b'\\' {
            index += 1 + usize::from(index + 1 < bytes.len());
            continue;
        }
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
            index += 1;
            continue;
        }
        match byte {
            b'\'' | b'"' => {
                quote = Some(byte);
                index += 1;
            }
            b'(' => {
                depth += 1;
                index += 1;
            }
            b')' => {
                depth -= 1;
                index += 1;
                if depth == 0 {
                    return (index, true);
                }
            }
            _ => index += 1,
        }
    }
    (bytes.len(), false)
}

fn backtick_end(bytes: &[u8], start: usize) -> (usize, bool) {
    let mut index = start;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 1 + usize::from(index + 1 < bytes.len()),
            b'`' => return (index, true),
            _ => index += 1,
        }
    }
    (bytes.len(), false)
}

pub(super) fn substitution_bodies(command: &str) -> Vec<&str> {
    let bytes = command.as_bytes();
    let mut bodies = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            index += 1 + usize::from(index + 1 < bytes.len());
            continue;
        }
        if bytes[index] == b'`' {
            let start = index + 1;
            let (end, closed) = backtick_end(bytes, start);
            bodies.push(&command[start..end]);
            index = if closed { end + 1 } else { bytes.len() };
            continue;
        }
        let opens =
            matches!(bytes[index], b'$' | b'<' | b'>') && bytes.get(index + 1) == Some(&b'(');
        if !opens {
            index += 1;
            continue;
        }
        let start = index + 2;
        let (end, closed) = scan_substitution_end(bytes, start);
        if closed {
            bodies.push(&command[start..end - 1]);
            index = end;
        } else {
            bodies.push(&command[start..]);
            index = bytes.len();
        }
    }
    bodies
}
