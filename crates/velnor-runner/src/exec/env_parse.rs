// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/command_files.rs

use super::ExecError;

fn entry(name: &str, value: &str, line: &str) -> Result<(String, String), ExecError> {
    if name.is_empty() {
        return Err(ExecError::FileCommand(format!(
            "Invalid format '{line}'. Name must not be empty"
        )));
    }
    Ok((name.to_owned(), value.to_owned()))
}

fn heredoc(
    contents: &str,
    index: &mut usize,
    name: &str,
    delimiter: &str,
    line: &str,
) -> Result<(String, String), ExecError> {
    if name.is_empty() || delimiter.is_empty() {
        return Err(ExecError::FileCommand(format!(
            "Invalid format '{line}'. Name must not be empty and delimiter must not be empty"
        )));
    }
    let start = *index;
    let mut end = *index;
    loop {
        let Some((body, newline)) = read_line(contents, index) else {
            return Err(ExecError::FileCommand(format!(
                "Invalid value. Matching delimiter not found '{delimiter}'"
            )));
        };
        if body == delimiter {
            return Ok((name.to_owned(), contents[start..end].to_owned()));
        }
        if !newline {
            return Err(ExecError::FileCommand(
                "Invalid value. EOF marker missing new line.".to_owned(),
            ));
        }
        end = *index - 1;
    }
}

fn read_line<'a>(contents: &'a str, index: &mut usize) -> Option<(&'a str, bool)> {
    if *index >= contents.len() {
        return None;
    }
    let start = *index;
    if let Some(offset) = contents[start..].find('\n') {
        *index = start + offset + 1;
        Some((&contents[start..start + offset], true))
    } else {
        *index = contents.len();
        Some((&contents[start..], false))
    }
}

pub(super) fn parse(contents: &str) -> (Vec<(String, String)>, Option<ExecError>) {
    let mut commands = Vec::new();
    let error = parse_into(contents, &mut commands).err();
    (commands, error)
}

fn parse_into(contents: &str, commands: &mut Vec<(String, String)>) -> Result<(), ExecError> {
    let mut index = 0;
    while let Some((line, _)) = read_line(contents, &mut index) {
        if line.is_empty() {
            continue;
        }
        let equals = line.find('=');
        let marker = line.find("<<");
        if let (Some(equals), Some(marker)) = (equals, marker)
            && equals < marker
        {
            commands.push(entry(&line[..equals], &line[equals + 1..], line)?);
        } else if let Some((name, delimiter)) = line.split_once("<<") {
            commands.push(heredoc(contents, &mut index, name, delimiter, line)?);
        } else if let Some((name, value)) = line.split_once('=') {
            commands.push(entry(name, value, line)?);
        } else {
            return Err(ExecError::FileCommand(format!("Invalid format '{line}'")));
        }
    }
    Ok(())
}
