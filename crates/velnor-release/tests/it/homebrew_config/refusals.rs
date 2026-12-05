// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::HomebrewError;

use super::{HEADER, IDENTITY, LINUX, formula, keys, tweaked, widget};

pub(super) type Refusal = (&'static str, String, HomebrewError);

fn source(value: &str) -> HomebrewError {
    HomebrewError::InvalidSource {
        formula: widget(),
        value: value.to_owned(),
    }
}

fn signer(value: &str) -> HomebrewError {
    HomebrewError::InvalidSigner {
        formula: widget(),
        value: value.to_owned(),
    }
}

fn tag(value: &str) -> HomebrewError {
    HomebrewError::UnsupportedTag {
        formula: widget(),
        value: value.to_owned(),
    }
}

fn name(value: &str) -> HomebrewError {
    HomebrewError::InvalidFormulaName {
        name: value.to_owned(),
    }
}

fn app(value: &str) -> HomebrewError {
    HomebrewError::InvalidBotApp {
        value: value.to_owned(),
    }
}

fn expression(key: &str, value: &str) -> HomebrewError {
    HomebrewError::ExpressionInValue {
        key: key.to_owned(),
        value: value.to_owned(),
    }
}

pub(super) fn identity_refusals() -> Vec<Refusal> {
    let twice = format!("{HEADER}\n{0}\n{0}", formula(IDENTITY, "", LINUX));
    let workflow = ".github/workflows/release.yml";
    vec![
        (
            "wrong schema",
            tweaked("schema = 1", "schema = 2"),
            HomebrewError::WrongSchema { found: 2 },
        ),
        ("no formulas", HEADER.to_owned(), HomebrewError::NoFormulas),
        (
            "missing bot_app",
            keys("").replace(HEADER, "schema = 1\n"),
            app(""),
        ),
        (
            "upper-case bot_app",
            tweaked("acme-tap-bot", "Tailrocks-Bot"),
            app("Tailrocks-Bot"),
        ),
        (
            "a formula twice",
            twice,
            HomebrewError::DuplicateFormula { name: widget() },
        ),
        (
            "a leading digit",
            tweaked("\"widget\"", "\"1tool\""),
            name("1tool"),
        ),
        (
            "a trailing dash",
            tweaked("\"widget\"", "\"foo-\""),
            name("foo-"),
        ),
        (
            "a double dash",
            tweaked("\"widget\"", "\"foo--bar\""),
            name("foo--bar"),
        ),
        (
            "one source component",
            tweaked("acme/widget", "acme"),
            source("acme"),
        ),
        (
            "three source components",
            tweaked("acme/widget", "a/b/c"),
            source("a/b/c"),
        ),
        (
            "a source owner with a leading dash",
            tweaked("acme/widget", "-a/w"),
            source("-a/w"),
        ),
        (
            "a source repository of dots",
            tweaked("acme/widget", "acme/.."),
            source("acme/.."),
        ),
        (
            "a signer in a subdirectory",
            tweaked(workflow, ".github/workflows/x/r.yml"),
            signer(".github/workflows/x/r.yml"),
        ),
        (
            "a signer outside workflows",
            tweaked(workflow, "release.yml"),
            signer("release.yml"),
        ),
        (
            "a signer that is not yaml",
            tweaked(workflow, ".github/workflows/r.txt"),
            signer(".github/workflows/r.txt"),
        ),
        (
            "an expression in the source",
            tweaked("acme/widget", "${{ x }}"),
            expression("source", "${{ x }}"),
        ),
        (
            "an expression in the bot app",
            tweaked("acme-tap-bot", "${{ y }}"),
            expression("bot_app", "${{ y }}"),
        ),
    ]
}

pub(super) fn tag_refusals() -> Vec<Refusal> {
    let preview = tweaked("v{{ version }}", "preview-{{ commit }}");
    vec![
        (
            "a tag without its dash",
            tweaked("v{{ version }}", "toolsv{{ version }}"),
            tag("toolsv{{ version }}"),
        ),
        (
            "an upper-case prefix",
            tweaked("v{{ version }}", "Tools-v{{ version }}"),
            tag("Tools-v{{ version }}"),
        ),
        (
            "a plain version",
            tweaked("v{{ version }}", "1.0.0"),
            tag("1.0.0"),
        ),
        (
            "a preview tag on the stable channel",
            preview,
            HomebrewError::PreviewTagNeedsPreviewChannel { formula: widget() },
        ),
        (
            "the preview channel on a stable tag",
            keys("channel = \"preview\"\n"),
            HomebrewError::PreviewChannelNeedsPreviewTag { formula: widget() },
        ),
    ]
}
