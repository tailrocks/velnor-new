// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

pub(crate) const MAX_PLIST_BYTES: usize = 1 << 20;
const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlistValue {
    Dict(BTreeMap<String, Self>),
    Array(Vec<Self>),
    String(String),
    Data(Vec<u8>),
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlistError;

pub(crate) fn valid_bundle_executable(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && !name.contains("..")
        && name
            .bytes()
            .all(|byte| (0x20..=0x7E).contains(&byte) && !matches!(byte, b'/' | b'\\'))
}

struct Parser<'a> {
    rest: &'a str,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        self.rest = self
            .rest
            .trim_start_matches(|c: char| c.is_ascii_whitespace());
    }

    fn skip_misc(&mut self) -> Result<(), PlistError> {
        loop {
            self.skip_ws();
            if self.rest.starts_with("<!--") {
                let Some(end) = self.rest.find("-->") else {
                    return Err(PlistError);
                };
                self.rest = &self.rest[end + 3..];
            } else if self.rest.starts_with("<?") {
                let Some(end) = self.rest.find("?>") else {
                    return Err(PlistError);
                };
                self.rest = &self.rest[end + 2..];
            } else {
                return Ok(());
            }
        }
    }

    fn skip_doctype(&mut self) -> Result<(), PlistError> {
        if !self.rest.starts_with("<!DOCTYPE") {
            return Ok(());
        }
        let mut bytes = self.rest.as_bytes().iter().copied().enumerate();
        let mut quote: Option<u8> = None;
        let mut bracket_depth = 0usize;
        for (idx, b) in bytes.by_ref() {
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' => {
                    bracket_depth += 1;
                    if bracket_depth > 2 {
                        return Err(PlistError);
                    }
                }
                b']' => {
                    bracket_depth = bracket_depth.checked_sub(1).ok_or(PlistError)?;
                }
                b'>' if bracket_depth == 0 => {
                    self.rest = &self.rest[idx + 1..];
                    return Ok(());
                }
                _ => {}
            }
        }
        Err(PlistError)
    }

    fn read_open_tag(&mut self) -> Result<(&'a str, bool), PlistError> {
        self.skip_misc()?;
        let body = self.rest.strip_prefix('<').ok_or(PlistError)?;
        if body.starts_with(['/', '!', '?']) {
            return Err(PlistError);
        }
        let name_len = body
            .bytes()
            .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
            .unwrap_or(body.len());
        if name_len == 0 {
            return Err(PlistError);
        }
        let name = &body[..name_len];
        let after_name = &body[name_len..];
        let first_after = after_name.as_bytes().first().copied().ok_or(PlistError)?;
        if !first_after.is_ascii_whitespace() && !matches!(first_after, b'>' | b'/') {
            return Err(PlistError);
        }
        let (close_idx, self_closing) = scan_tag_end(after_name)?;
        self.rest = &after_name[close_idx + 1..];
        Ok((name, self_closing))
    }

    fn read_close_tag(&mut self, expected: &str) -> Result<(), PlistError> {
        let tail = self.rest.strip_prefix("</").ok_or(PlistError)?;
        let after = tail.strip_prefix(expected).ok_or(PlistError)?;
        let after_ws = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let after_gt = after_ws.strip_prefix('>').ok_or(PlistError)?;
        self.rest = after_gt;
        Ok(())
    }

    fn peek_close_tag(&mut self, expected: &str) -> bool {
        let Some(tail) = self.rest.strip_prefix("</") else {
            return false;
        };
        let Some(after) = tail.strip_prefix(expected) else {
            return false;
        };
        after
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .starts_with('>')
    }

    fn read_text_until(&mut self, tag: &str) -> Result<String, PlistError> {
        let mut out = String::new();
        loop {
            if self.peek_close_tag(tag) {
                self.read_close_tag(tag)?;
                return Ok(out);
            }
            if self.rest.starts_with("<![CDATA[") {
                let inner = &self.rest[9..];
                let end = inner.find("]]>").ok_or(PlistError)?;
                out.push_str(&inner[..end]);
                self.rest = &inner[end + 3..];
                continue;
            }
            if self.rest.starts_with("<!--") {
                let end = self.rest.find("-->").ok_or(PlistError)?;
                self.rest = &self.rest[end + 3..];
                continue;
            }
            if self.rest.is_empty() || self.rest.starts_with('<') {
                return Err(PlistError);
            }
            let next = self.rest.find(['<', '&']).unwrap_or(self.rest.len());
            out.push_str(&self.rest[..next]);
            self.rest = &self.rest[next..];
            if self.rest.starts_with('&') {
                let end = self.rest.find(';').ok_or(PlistError)?;
                let ch = decode_entity(&self.rest[1..end])?;
                out.push(ch);
                self.rest = &self.rest[end + 1..];
            }
        }
    }

    fn parse_dict(&mut self, depth: usize) -> Result<BTreeMap<String, PlistValue>, PlistError> {
        let mut map = BTreeMap::new();
        loop {
            self.skip_misc()?;
            if self.peek_close_tag("dict") {
                self.read_close_tag("dict")?;
                return Ok(map);
            }
            let (tag, self_closing) = self.read_open_tag()?;
            if tag != "key" {
                return Err(PlistError);
            }
            let key = if self_closing {
                String::new()
            } else {
                self.read_text_until("key")?
            };
            let value = self.parse_value(depth + 1)?;
            if map.insert(key, value).is_some() {
                return Err(PlistError);
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Vec<PlistValue>, PlistError> {
        let mut items = Vec::new();
        loop {
            self.skip_misc()?;
            if self.peek_close_tag("array") {
                self.read_close_tag("array")?;
                return Ok(items);
            }
            items.push(self.parse_value(depth + 1)?);
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<PlistValue, PlistError> {
        if depth >= MAX_DEPTH {
            return Err(PlistError);
        }
        let (tag, self_closing) = self.read_open_tag()?;
        match tag {
            "dict" => {
                if self_closing {
                    Ok(PlistValue::Dict(BTreeMap::new()))
                } else {
                    Ok(PlistValue::Dict(self.parse_dict(depth)?))
                }
            }
            "array" => {
                if self_closing {
                    Ok(PlistValue::Array(Vec::new()))
                } else {
                    Ok(PlistValue::Array(self.parse_array(depth)?))
                }
            }
            "string" => {
                if self_closing {
                    Ok(PlistValue::String(String::new()))
                } else {
                    Ok(PlistValue::String(self.read_text_until("string")?))
                }
            }
            "data" => {
                if self_closing {
                    Ok(PlistValue::Data(Vec::new()))
                } else {
                    let raw = self.read_text_until("data")?;
                    let compact: Vec<u8> =
                        raw.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
                    let decoded = STANDARD.decode(compact).map_err(|_| PlistError)?;
                    Ok(PlistValue::Data(decoded))
                }
            }
            "true" | "false" | "integer" | "real" | "date" => {
                if !self_closing {
                    let _ = self.read_text_until(tag)?;
                }
                Ok(PlistValue::Other)
            }
            _ => Err(PlistError),
        }
    }
}

fn scan_tag_end(text: &str) -> Result<(usize, bool), PlistError> {
    let mut quote: Option<u8> = None;
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'<' => return Err(PlistError),
            b'/' if bytes.get(idx + 1) == Some(&b'>') => return Ok((idx + 1, true)),
            b'>' => return Ok((idx, false)),
            _ => {}
        }
    }
    Err(PlistError)
}

fn decode_entity(entity: &str) -> Result<char, PlistError> {
    match entity {
        "amp" => Ok('&'),
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "quot" => Ok('"'),
        "apos" => Ok('\''),
        _ if entity.starts_with('#') => {
            let code = if let Some(hex) = entity.strip_prefix("#x") {
                u32::from_str_radix(hex, 16).map_err(|_| PlistError)?
            } else if let Some(dec) = entity.strip_prefix('#') {
                dec.parse::<u32>().map_err(|_| PlistError)?
            } else {
                return Err(PlistError);
            };
            if code == 0 {
                return Err(PlistError);
            }
            char::from_u32(code).ok_or(PlistError)
        }
        _ => Err(PlistError),
    }
}

pub(crate) fn parse_xml_plist(bytes: &[u8]) -> Result<BTreeMap<String, PlistValue>, PlistError> {
    if bytes.len() > MAX_PLIST_BYTES {
        return Err(PlistError);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| PlistError)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = Parser { rest: text };
    parser.skip_misc()?;
    parser.skip_doctype()?;
    let (root_tag, self_closing) = parser.read_open_tag()?;
    if root_tag != "plist" || self_closing {
        return Err(PlistError);
    }
    let PlistValue::Dict(dict) = parser.parse_value(0)? else {
        return Err(PlistError);
    };
    parser.skip_misc()?;
    parser.read_close_tag("plist")?;
    parser.skip_misc()?;
    if !parser.rest.is_empty() {
        return Err(PlistError);
    }
    Ok(dict)
}
