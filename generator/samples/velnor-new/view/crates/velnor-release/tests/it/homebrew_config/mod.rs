// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::{
    BotApp, Channel, ContentProblem, DEFAULT_MACOS_DEPLOYMENT_TARGET, FormulaConfig, FormulaName,
    FormulaTest, HomebrewConfig, HomebrewError, IdentityProblem, PlatformProblem, ReleaseTarget,
    SourceRepo, TagForm, parse_config,
};

use crate::fixture::TestResult;

mod accepted;
mod cask;
mod conflicts;
mod expressions;
mod grammar;
mod refusals;
mod refusals_more;

const HEADER: &str = "schema = 1\nbot_app = \"acme-tap-bot\"\n";
const IDENTITY: &str = "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n";
const LINUX: &str = "linux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n";
const ARM: &str = "macos-arm64 = \"widget-aarch64-apple-darwin.tar.gz\"\n";
const INTEL: &str = "macos-x64 = \"widget-x86_64-apple-darwin.tar.gz\"\n";
const TEST_TABLE: &str = "\n[formula.test]\n";

fn formula(identity: &str, keys: &str, platforms: &str) -> String {
    format!("[[formula]]\n{identity}{keys}\n[formula.platforms]\n{platforms}")
}

fn document(keys: &str, platforms: &str) -> String {
    format!("{HEADER}\n{}", formula(IDENTITY, keys, platforms))
}

fn keys(keys: &str) -> String {
    document(keys, LINUX)
}

fn platforms(platforms: &str) -> String {
    document("", platforms)
}

fn with_test(test: &str) -> String {
    format!("{}{TEST_TABLE}{test}", keys(""))
}

fn tweaked(from: &str, to: &str) -> String {
    let base = keys("");
    assert!(base.contains(from), "the base document has no {from:?}");
    base.replace(from, to)
}

fn widget() -> String {
    "widget".to_owned()
}

fn identity(problem: IdentityProblem) -> HomebrewError {
    HomebrewError::Identity {
        formula: widget(),
        problem,
    }
}

fn platform(problem: PlatformProblem) -> HomebrewError {
    HomebrewError::Platform {
        formula: widget(),
        problem,
    }
}

fn content(problem: ContentProblem) -> HomebrewError {
    HomebrewError::Content {
        formula: widget(),
        problem,
    }
}

fn first(config: &HomebrewConfig) -> Result<&FormulaConfig, &'static str> {
    config.formulas.first().ok_or("no formula")
}

#[test]
fn the_documented_example_parses_into_its_domain_types() -> TestResult {
    let text = "schema = 1\nbot_app = \"tailrocks-tap-bot\"\n\n[[formula]]\nname = \"taskrock\"\nsource = \"tailrocks/taskrock\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\nbin = \"taskrock\"\nmanifest = \"crates/taskrock/Cargo.toml\"\ndepends_on = [\"gh\"]\nlinux_packages = []\n\n[formula.platforms]\nlinux-x64 = \"taskrock-x86_64-unknown-linux-musl.tar.gz\"\n\n[formula.test]\nargs = [\"template\", \"Bug\"]\nexpect = \"## What happens\"\n";
    let config = parse_config(text)?;
    assert_eq!(config.bot_app, BotApp::parse("tailrocks-tap-bot")?);
    assert_eq!(config.formulas.len(), 1);
    let formula = first(&config)?;
    assert_eq!(formula.name, FormulaName::parse("taskrock")?);
    assert_eq!(
        formula.source,
        SourceRepo {
            owner: "tailrocks".to_owned(),
            name: "taskrock".to_owned()
        }
    );
    assert_eq!(formula.signer, ".github/workflows/release.yml");
    assert_eq!(formula.tag, TagForm::V);
    assert_eq!(formula.bin, "taskrock");
    assert_eq!(formula.manifest, "crates/taskrock/Cargo.toml");
    assert_eq!(formula.depends_on, ["gh"]);
    assert_eq!(
        formula.conflicts_with,
        Vec::<velnor_release::FormulaName>::new()
    );
    assert_eq!(formula.linux_packages, Vec::<String>::new());
    assert_eq!(
        formula.assets,
        BTreeMap::from([(
            ReleaseTarget::LinuxX64,
            "taskrock-x86_64-unknown-linux-musl.tar.gz".to_owned()
        )])
    );
    assert_eq!(
        formula.test,
        Some(FormulaTest {
            args: vec!["template".to_owned(), "Bug".to_owned()],
            expect: "## What happens".to_owned(),
        })
    );
    Ok(())
}

#[test]
fn a_minimal_formula_gets_the_documented_defaults() -> TestResult {
    let config = parse_config(&keys(""))?;
    let formula = first(&config)?;
    assert_eq!(formula.bin, "widget");
    assert_eq!(formula.manifest, "Cargo.toml");
    assert_eq!(formula.depends_on, Vec::<String>::new());
    assert_eq!(formula.linux_packages, Vec::<String>::new());
    assert_eq!(
        formula.macos_deployment_target,
        DEFAULT_MACOS_DEPLOYMENT_TARGET
    );
    assert_eq!(formula.channel, Channel::Stable);
    assert_eq!(formula.test, None);
    Ok(())
}
