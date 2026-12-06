// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_workflows::{Invoked, invoked};

const RELEASE_PLZ: &str = "release-plz";
const REFUSAL: [&str; 3] = ["velnor-ci", "release", "check-config"];

fn unquoted(word: &str) -> &str {
    word.trim_matches(|c| c == '"' || c == '\'')
}

fn words(call: &Invoked) -> Vec<String> {
    let (Invoked::Command(words) | Invoked::Opaque(words)) = call;
    let mut words: Vec<String> = words.iter().map(|word| unquoted(word).to_owned()).collect();
    words.dedup();
    words
}

fn is_release_plz(word: &str) -> bool {
    word.rsplit('/').next() == Some(RELEASE_PLZ)
}

fn config_of(words: &[String]) -> Option<String> {
    words.iter().enumerate().find_map(|(index, word)| {
        match word.strip_prefix("--config=") {
            Some(path) => Some(path.to_owned()),
            None if word == "--config" => words.get(index + 1).cloned(),
            None => None,
        }
    })
}

pub(crate) fn release_plz_configs(run: &str) -> Vec<Option<String>> {
    invoked(run)
        .iter()
        .filter_map(|call| {
            let words = words(call);
            let runs = match call {
                Invoked::Command(_) => words.first().is_some_and(|word| is_release_plz(word)),
                Invoked::Opaque(_) => words.iter().any(|word| is_release_plz(word)),
            };
            runs.then(|| config_of(&words))
        })
        .collect()
}

pub(crate) fn refused_configs(run: &str) -> Vec<String> {
    invoked(run)
        .iter()
        .filter_map(|call| {
            let words = words(call);
            let start = words
                .windows(REFUSAL.len())
                .position(|window| window == REFUSAL)?;
            Some(
                words[start + REFUSAL.len()..]
                    .iter()
                    .take_while(|word| !word.starts_with("--"))
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
}
