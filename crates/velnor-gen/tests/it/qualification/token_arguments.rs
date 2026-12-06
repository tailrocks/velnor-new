// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{TestResult, document, repo};
use crate::golden::{sample_dirs, samples};

const STDIN_HEADER: &str = "--header @-";
const AUTHORIZATION_IN_ARGUMENTS: &str = "authorization in the arguments";

fn word_length(text: &str) -> usize {
    let mut chars = text.char_indices();
    let Some((_, first)) = chars.next() else {
        return 0;
    };
    if first == '"' || first == '\'' {
        let mut escaped = false;
        for (at, c) in chars {
            if c == first && !escaped {
                return at + 1;
            }
            escaped = first == '"' && c == '\\' && !escaped;
        }
        return text.len();
    }
    text.find(char::is_whitespace).unwrap_or(text.len())
}

fn split_here_string(line: &str) -> (String, String) {
    let Some(at) = line.find("<<<") else {
        return (line.to_owned(), String::new());
    };
    let after = line[at + 3..].trim_start();
    let length = word_length(after);
    (
        format!("{} {}", &line[..at], &after[length..]),
        after[..length].to_owned(),
    )
}

fn token_names(arguments: &str) -> Vec<String> {
    arguments
        .match_indices('$')
        .filter_map(|(at, _)| {
            let rest = &arguments[at + 1..];
            if let Some(expression) = rest.strip_prefix("{{") {
                let end = expression.find("}}")?;
                return expression[..end]
                    .to_ascii_lowercase()
                    .contains("token")
                    .then(|| expression[..end].trim().to_owned());
            }
            let rest = rest.strip_prefix('{').unwrap_or(rest);
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            name.to_ascii_uppercase()
                .ends_with("TOKEN")
                .then_some(name)
        })
        .collect()
}

fn invocations<'a>(line: &'a str, program: &str) -> Vec<&'a str> {
    line.match_indices(program)
        .filter(|(at, _)| {
            line[..*at].chars().next_back().is_none_or(|before| {
                before.is_whitespace() || matches!(before, '(' | '"' | '`' | ';' | '&' | '|' | '/')
            }) && line[at + program.len()..]
                .chars()
                .next()
                .is_some_and(char::is_whitespace)
        })
        .map(|(at, _)| &line[at..])
        .collect()
}

fn leaks(command: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in command.replace("\\\n", " ").lines() {
        let (arguments, _) = split_here_string(line);
        found.extend(token_names(&arguments).into_iter().map(|name| format!("token {name}")));
        for curl in invocations(line, "curl") {
            let (arguments, here_string) = split_here_string(curl);
            if arguments.to_ascii_lowercase().contains("authorization") {
                found.push(AUTHORIZATION_IN_ARGUMENTS.to_owned());
            } else if here_string.to_ascii_lowercase().contains("authorization")
                && !arguments.contains(STDIN_HEADER)
            {
                found.push("stdin header missing".to_owned());
            }
        }
        for api in invocations(line, "gh api") {
            if split_here_string(api)
                .0
                .to_ascii_lowercase()
                .contains("authorization")
            {
                found.push(AUTHORIZATION_IN_ARGUMENTS.to_owned());
            }
        }
    }
    found
}

fn run_texts(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                match (key.as_str(), inner) {
                    ("run", Value::String(run)) => found.push(run.clone()),
                    _ => run_texts(inner, found),
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| run_texts(item, found)),
        _ => {}
    }
}

fn files_with(directory: &Path, extension: &str) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Ok(Vec::new());
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|found| found == extension) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

#[test]
fn the_scanner_flags_a_token_or_a_header_in_an_argument_and_passes_the_stdin_form() {
    let cases: [(&str, usize); 28] = [
        (
            "curl --fail --header @- --header \"Accept: x\" \"$URL\" <<<\"Authorization: Bearer $GH_TOKEN\"",
            0,
        ),
        (
            "jobs=\"$(curl --fail \\\n  --header @- \\\n  \"$URL\" \\\n  <<<\"Authorization: Bearer ${GITHUB_TOKEN}\")\"",
            0,
        ),
        ("test -n \"$ACTIONS_ID_TOKEN_REQUEST_URL\"", 0),
        ("curl --fail --output file \"$URL\"", 0),
        (
            "curl --header \"Authorization: Bearer $GH_TOKEN\" \"$URL\"",
            2,
        ),
        ("curl --header \"authorization: Bearer x\" \"$URL\"", 1),
        (
            "curl --header @- \"$URL\" <<<\"Authorization: Bearer $T\" --data \"$GH_TOKEN\"",
            1,
        ),
        (
            "curl --header @- \"$URL\" <<<'Authorization: x' --data ${GITHUB_TOKEN}",
            1,
        ),
        ("echo $gh_token", 1),
        ("echo \"${github_token}\"", 1),
        ("echo \"${Git_Token}\"", 1),
        ("curl \"$URL\" --data \"${{ github.token }}\"", 1),
        ("tool --value ${{ secrets.GITHUB_TOKEN }}", 1),
        ("tool --value ${{ github.sha }}", 0),
        (
            "curl --header @- \"$A\" <<<\"Authorization: Bearer $GH_TOKEN\"\ncurl --header \"Authorization: Bearer $GH_TOKEN\" \"$B\"",
            2,
        ),
        (
            "curl --fail \"$URL\" <<<\"Authorization: Bearer $GH_TOKEN\"",
            1,
        ),
        (
            "curl --header @- \"$URL\" <<<\"Authorization: x\"\ncurl --header \"Authorization: y\" \"$URL\"",
            1,
        ),
        (
            "true;curl --header \"Authorization: Bearer x\" \"$URL\"",
            1,
        ),
        (
            "true&&curl --header \"Authorization: Bearer x\" \"$URL\"",
            1,
        ),
        (
            "true||curl --header \"Authorization: Bearer x\" \"$URL\"",
            1,
        ),
        (
            "true|curl --header \"Authorization: Bearer x\" \"$URL\"",
            1,
        ),
        ("/usr/bin/curl -H \"Authorization: Bearer x\" \"$URL\"", 1),
        (
            "true;curl --header @- \"$URL\" <<<\"Authorization: Bearer $GH_TOKEN\"",
            0,
        ),
        ("/usr/bin/curl --fail --output file \"$URL\"", 0),
        ("gh api -H \"Authorization: token $GH_PAT\" /user", 1),
        ("gh api --header \"Authorization: token $GH_PAT\" /user", 1),
        ("true;/usr/bin/gh api -H \"Authorization: x\" /user", 1),
        ("gh api repos/x/y --jq .name", 0),
    ];
    for (command, expected) in cases {
        assert_eq!(leaks(command).len(), expected, "{command}");
    }
}

#[test]
fn no_workflow_and_no_qualification_script_puts_a_token_in_a_command_argument() -> TestResult {
    let mut directories = vec![repo(".github/workflows")];
    for sample in sample_dirs(&samples())? {
        directories.push(sample.join("expected/.github/workflows"));
        directories.push(sample.join("view/.github/workflows"));
    }
    let mut commands: Vec<(PathBuf, String)> = Vec::new();
    for directory in &directories {
        for file in files_with(directory, "yml")? {
            let mut runs = Vec::new();
            run_texts(&document(&fs::read_to_string(&file)?)?, &mut runs);
            commands.extend(runs.into_iter().map(|run| (file.clone(), run)));
        }
    }
    for script in files_with(&repo("qualification"), "sh")? {
        commands.push((script.clone(), fs::read_to_string(&script)?));
    }
    assert_ne!(commands.len(), 0);
    let found: Vec<String> = commands
        .iter()
        .flat_map(|(origin, command)| {
            leaks(command)
                .into_iter()
                .map(move |leak| format!("{}: {leak}", origin.display()))
        })
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
    Ok(())
}
