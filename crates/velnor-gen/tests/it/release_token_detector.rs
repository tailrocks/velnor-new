// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

const WRAPPERS: [&str; 8] = ["env", "timeout", "nohup", "sudo", "exec", "xargs", "nice", "command"];
const SHELLS: [&str; 4] = ["bash", "sh", "zsh", "dash"];
const BUILD_TOOLS: [&str; 9] = ["make", "just", "npm", "node", "pnpm", "yarn", "bun", "python", "python3"];
const MAX_DEPTH: usize = 8;

pub(crate) fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn commands(text: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut started = false;
    let flush_word = |words: &mut Vec<String>, word: &mut String, started: &mut bool| {
        if *started {
            words.push(std::mem::take(word));
            *started = false;
        }
    };
    for character in text.chars() {
        let separator = matches!(character, ';' | '&' | '|' | '\n' | '\r' | '(' | ')' | '`');
        match quote {
            Some(open) if character == open => quote = None,
            Some('"') if matches!(character, '(' | ')' | '`') => {
                flush_word(&mut words, &mut word, &mut started);
                commands.push(std::mem::take(&mut words));
            }
            Some(_) => {
                word.push(character);
                started = true;
            }
            None if character == '\'' || character == '"' => {
                quote = Some(character);
                started = true;
            }
            None if separator => {
                flush_word(&mut words, &mut word, &mut started);
                commands.push(std::mem::take(&mut words));
            }
            None if character.is_whitespace() => flush_word(&mut words, &mut word, &mut started),
            None => {
                word.push(character);
                started = true;
            }
        }
    }
    flush_word(&mut words, &mut word, &mut started);
    commands.push(words);
    commands.into_iter().filter(|command| !command.is_empty()).collect()
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn strip_prefixes(mut words: &[String]) -> &[String] {
    loop {
        let Some(first) = words.first().map(String::as_str) else { return words };
        if is_assignment(first) {
            words = &words[1..];
        } else if WRAPPERS.contains(&first) {
            words = &words[1..];
            while let Some(next) = words.first() {
                let numeric = first == "timeout" && next.starts_with(|c: char| c.is_ascii_digit());
                if next.starts_with('-') || numeric || (first == "env" && is_assignment(next)) {
                    words = &words[1..];
                } else {
                    break;
                }
            }
        } else if first == "." || first == "source" {
            words = words.get(2..).unwrap_or_default();
        } else if first == "run" && words.contains(&"--".to_owned()) {
            let at = words.iter().position(|word| word == "--").unwrap_or(0);
            words = &words[at + 1..];
        } else if first.ends_with("velnor-ci") || first == "mise" {
            let marker = words.iter().position(|word| word == "--");
            let sub = words[1..].iter().find(|word| !word.starts_with('-')).map(String::as_str);
            match marker {
                Some(at) if matches!(sub, Some("exec" | "run")) && !(first == "mise" && sub == Some("run")) => {
                    words = &words[at + 1..];
                }
                _ => return words,
            }
        } else {
            return words;
        }
    }
}

fn program_kind(words: &[String], checks: &BTreeSet<String>, depth: usize) -> Option<&'static str> {
    let words = strip_prefixes(words);
    let program = words.first()?.as_str();
    let rest = &words[1..];
    if SHELLS.contains(&program) {
        let script = rest.iter().position(|word| !word.starts_with('-'));
        return match rest.iter().position(|word| word.starts_with('-') && word.ends_with('c')) {
            Some(at) if depth < MAX_DEPTH => rest.get(at + 1).and_then(|code| offence_at(code, checks, depth + 1)),
            Some(_) => Some("a nested shell"),
            None => script.map(|_| "a repository script"),
        };
    }
    if program == "mise" && rest.iter().find(|word| !word.starts_with('-')).is_some_and(|word| word == "run" || word == "r") {
        return Some("mise run");
    }
    if program.contains('/') {
        return Some("a path program");
    }
    if program.starts_with("cargo") {
        return Some("cargo");
    }
    BUILD_TOOLS.contains(&program).then_some("a build tool")
}

fn offence_at(run: &str, checks: &BTreeSet<String>, depth: usize) -> Option<&'static str> {
    let collapsed = collapse(run);
    if checks.iter().any(|check| collapse(check) == collapsed) {
        return Some("a release check");
    }
    commands(run).iter().find_map(|command| {
        let joined = collapse(&command.join(" "));
        if checks.iter().any(|check| collapse(check) == joined) {
            return Some("a release check");
        }
        program_kind(command, checks, depth)
    })
}

pub(crate) fn offence(run: &str, checks: &BTreeSet<String>) -> Option<&'static str> {
    offence_at(run, checks, 0)
}

#[test]
fn the_detector_names_each_kind_of_repository_code() {
    let checks = BTreeSet::from(["bash scripts/check.sh".to_owned(), "make  verify\n  --all".to_owned()]);
    for (run, kind) in [
        ("./app --version", "a path program"),
        ("cd x && ./app check-tag \"$TAG\"", "a path program"),
        ("timeout 10 ./app", "a path program"),
        ("env -i ./app", "a path program"),
        ("env A=b nohup sudo ./app", "a path program"),
        ("A=b ./app", "a path program"),
        ("bash -c './app'", "a path program"),
        ("sh -c \"make build\"", "a build tool"),
        ("bash -ec 'echo x; ./app'", "a path program"),
        ("make build", "a build tool"),
        ("just check", "a build tool"),
        ("npm test", "a build tool"),
        ("node build.js", "a build tool"),
        ("target/release/app", "a path program"),
        ("\"$PWD/app\" --version", "a path program"),
        ("echo $(./app)", "a path program"),
        ("echo \"$(./app)\"", "a path program"),
        ("echo `./app`", "a path program"),
        ("a | ./app", "a path program"),
        ("a || ./app", "a path program"),
        ("a & ./app", "a path program"),
        ("velnor-ci run -- cargo build", "cargo"),
        ("velnor-ci run --x -- cargo-nextest nextest run", "cargo"),
        (". \"$VELNOR_EXEC\" run -- cargo fetch", "cargo"),
        ("mise exec rust -- cargo fetch", "cargo"),
        ("mise --no-config exec 'rust@1' 'tool@2' -- make build", "a build tool"),
        ("mise run build", "mise run"),
        ("xargs ./app", "a path program"),
        ("bash tools/build.sh", "a repository script"),
        ("bash scripts/check.sh", "a release check"),
        ("make verify --all", "a release check"),
        ("bash   scripts/check.sh  ", "a release check"),
    ] {
        assert_eq!(offence(run, &checks), Some(kind), "{run}");
    }
    for run in [
        "mkdir -p dist",
        "gh release create v1",
        "rustup target add x",
        "velnor-ci release record",
        ". \"$VELNOR_EXEC\" sources stage --job-key a",
        "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"",
        "mise --no-config exec 'rust@1' -- rustc --version > app.rustc",
        "sha256sum a b > SUMS",
        "test -n \"$COMMIT\"",
    ] {
        assert_eq!(offence(run, &checks), None, "{run}");
    }
}
