// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const PROGRAMS: [&str; 22] = [
    "echo", "printf", "test", "[", "[[", "true", "false", "exit", "mkdir", "cd", "gh", "git", "curl", "tar",
    "sha256sum", "rustup", "velnor-ci", "cp", "mv", "rm", "chmod", "cat",
];
const RUSTUP_SUBCOMMANDS: [&str; 3] = ["toolchain", "target", "component"];
const LAUNCHER_ARGUMENT: &str = "$VELNOR_EXEC";

#[derive(Default)]
struct Reader {
    commands: Vec<Vec<String>>,
    words: Vec<String>,
    word: String,
    started: bool,
    redirect: bool,
}

impl Reader {
    fn end_word(&mut self) {
        if std::mem::take(&mut self.started) {
            let word = std::mem::take(&mut self.word);
            if !std::mem::take(&mut self.redirect) {
                self.words.push(word);
            }
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.redirect = false;
        self.commands.push(std::mem::take(&mut self.words));
    }

    fn push(&mut self, c: char) {
        self.word.push(c);
        self.started = true;
    }
}

pub(crate) fn commands(text: &str) -> Option<Vec<Vec<String>>> {
    let mut reader = Reader::default();
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(open) if c == open => quote = None,
            Some('"') if c == '\\' => {
                reader.push(c);
                reader.push(chars.next()?);
            }
            Some('"') if matches!(c, '(' | ')' | '`') => reader.end_command(),
            None if c == '\\' => (chars.next()? == '\n').then_some(())?,
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                reader.started = true;
            }
            None if matches!(c, ';' | '&' | '|' | '\n' | '\r' | '(' | ')' | '`') => reader.end_command(),
            None if matches!(c, '<' | '>') => {
                reader.end_word();
                while chars.next_if(|next| matches!(next, '<' | '>' | '&')).is_some() {}
                reader.redirect = true;
            }
            None if c.is_whitespace() => reader.end_word(),
            _ => reader.push(c),
        }
    }
    if quote.is_some() {
        return None;
    }
    reader.end_command();
    Some(reader.commands.into_iter().filter(|command| !command.is_empty()).collect())
}

fn command_is_listed(words: &[String]) -> bool {
    let Some(program) = words.first().map(String::as_str) else { return true };
    match program {
        "." => words.get(1).is_some_and(|word| word == LAUNCHER_ARGUMENT),
        "rustup" => words.get(1).is_some_and(|sub| RUSTUP_SUBCOMMANDS.contains(&sub.as_str())),
        _ => PROGRAMS.contains(&program),
    }
}

pub(crate) fn program_refusal(run: &str) -> Option<String> {
    let Some(commands) = commands(run) else { return Some("text the argv reader cannot split".to_owned()) };
    commands
        .iter()
        .find(|command| !command_is_listed(command))
        .map(|command| command.join(" ").chars().take(60).collect())
}
