// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

fn object_id(word: &str) -> Option<String> {
    let word = word.trim_matches(|ch: char| !ch.is_ascii_alphanumeric());
    let hex = word
        .bytes()
        .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'));
    (matches!(word.len(), 40 | 64) && hex).then(|| word.to_owned())
}

pub(super) enum Damage {
    Loose(String),
    Packed(String),
    Bad(String),
}

fn first_id(text: &str) -> Option<String> {
    text.split_whitespace().next().and_then(object_id)
}

fn empty_file_id(path: &str) -> Option<String> {
    let path = Path::new(path);
    let name = path.file_name()?.to_str()?;
    let fan_out = path.parent()?.file_name()?.to_str()?;
    object_id(&format!("{fan_out}{name}"))
}

fn damage(line: &str) -> Option<Damage> {
    let message = line
        .strip_prefix("error: ")
        .or_else(|| line.strip_prefix("fatal: "))?;
    if let Some(rest) = message.strip_prefix("unable to unpack ") {
        return rest
            .ends_with(" header")
            .then(|| first_id(rest))?
            .map(Damage::Loose);
    }
    if let Some(rest) = message.strip_prefix("loose object ") {
        return rest
            .ends_with(" is corrupt")
            .then(|| first_id(rest))?
            .map(Damage::Loose);
    }
    if let Some(rest) = message.strip_prefix("hash mismatch ") {
        return first_id(rest).map(Damage::Loose);
    }
    if let Some(rest) = message.strip_prefix("object file ") {
        return empty_file_id(rest.strip_suffix(" is empty")?).map(Damage::Loose);
    }
    if let Some(rest) = message.strip_prefix("packed object ") {
        let id = first_id(rest)?;
        rest.split_once("(stored in ")?
            .1
            .strip_suffix(") is corrupt")?;
        return Some(Damage::Packed(id));
    }
    for prefix in [
        "bad object ",
        "bad tree object ",
        "bad commit object ",
        "bad tag object ",
    ] {
        if let Some(id) = message.strip_prefix(prefix).and_then(first_id) {
            return Some(Damage::Bad(id));
        }
    }
    None
}

pub(super) fn reported(report: &str) -> Vec<Damage> {
    report.lines().filter_map(damage).collect()
}
