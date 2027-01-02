// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{PieceBuilder, escaped_character};

fn hex_digits(characters: &[(usize, char)], mut cursor: usize, max: usize) -> Option<(u32, usize)> {
    let mut value = 0u32;
    let mut digits = 0;
    while digits < max {
        let (_, character) = *characters.get(cursor)?;
        let digit = character.to_digit(16)?;
        value = value * 16 + digit;
        cursor += 1;
        digits += 1;
    }
    (digits > 0).then_some((value, cursor))
}

fn any_hex_digits(characters: &[(usize, char)], cursor: usize, max: usize) -> (u32, usize) {
    let mut value = 0u32;
    let mut digits = 0;
    while digits < max {
        let Some((_, character)) = characters.get(cursor + digits) else {
            break;
        };
        let Some(digit) = character.to_digit(16) else {
            break;
        };
        value = value * 16 + digit;
        digits += 1;
    }
    (value, digits)
}

fn octal_digits(characters: &[(usize, char)], cursor: usize) -> (u32, usize) {
    let mut value = 0u32;
    let mut digits = 0;
    while digits < 3 {
        let Some((_, character)) = characters.get(cursor + digits) else {
            break;
        };
        let Some(digit) = character.to_digit(8) else {
            break;
        };
        value = value * 8 + digit;
        digits += 1;
    }
    (value, digits)
}

fn simple_escape(escaped: char) -> Option<char> {
    Some(match escaped {
        'a' => '\x07',
        'b' => '\x08',
        'e' | 'E' => '\x1b',
        'f' => '\x0c',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'v' => '\x0b',
        '\\' => '\\',
        '\'' => '\'',
        '"' => '"',
        '?' => '?',
        _ => return None,
    })
}

fn ansi_c_escape(characters: &[(usize, char)], index: usize) -> Option<(char, usize)> {
    let (_, escaped) = *characters.get(index + 1)?;
    let cursor = index + 2;
    if let Some(decoded) = simple_escape(escaped) {
        return Some((decoded, cursor));
    }
    match escaped {
        'x' => {
            let (value, digits) = any_hex_digits(characters, cursor, 2);
            (digits > 0)
                .then_some(value)
                .and_then(char::from_u32)
                .map(|decoded| (decoded, cursor + digits))
        }
        'u' | 'U' => {
            let max = if escaped == 'u' { 4 } else { 8 };
            let (value, cursor) = hex_digits(characters, cursor, max)?;
            char::from_u32(value).map(|decoded| (decoded, cursor))
        }
        '0'..='7' => {
            let (value, digits) = octal_digits(characters, cursor - 1);
            char::from_u32(value).map(|decoded| (decoded, cursor - 1 + digits))
        }
        'c' => {
            let (_, control) = *characters.get(cursor)?;
            let value = if control == '?' {
                0x7f
            } else {
                (control as u32) & 0x1f
            };
            char::from_u32(value).map(|decoded| (decoded, cursor + 1))
        }
        _ => None,
    }
}

pub(super) fn step(characters: &[(usize, char)], index: &mut usize, builder: &mut PieceBuilder) {
    let (byte, _) = characters[*index];
    builder.start.get_or_insert(byte);
    builder.end = byte + 2;
    *index += 2;
    while *index < characters.len() {
        let (char_byte, character) = characters[*index];
        if character == '\'' {
            builder.end = char_byte + 1;
            *index += 1;
            break;
        }
        if character == '\\' {
            if let Some((decoded, next_index)) = ansi_c_escape(characters, *index) {
                let next_end = characters
                    .get(next_index - 1)
                    .map_or(char_byte + 1, |(start, character)| {
                        start + character.len_utf8()
                    });
                builder.push(decoded, char_byte, next_end);
                *index = next_index;
            } else if let Some((next_end, next)) = escaped_character(characters, *index) {
                builder.push('\\', char_byte, char_byte + 1);
                builder.push(next, char_byte + 1, next_end);
                *index += 2;
            } else {
                *index += 1;
            }
            continue;
        }
        builder.push(character, char_byte, char_byte + character.len_utf8());
        *index += 1;
    }
}
