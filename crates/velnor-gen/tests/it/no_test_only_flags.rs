use std::path::Path;

use velnor_gen::{expected_files, expected_with_notes};
use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::golden::{load, sample_dirs, samples};
use crate::pipeline::workflow;
use crate::private_sources::{SECTION, private_repo};
use crate::release_fixture::{APP, APP_MINT_FLOOR, LOCK, release_view};

const TEST_ONLY_FLAGS: [&str; 3] = ["--no-fixed-toolchain", "--trusted-dir", "--home"];

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn token_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
}

fn has_flag_token(line: &str, flag: &str) -> bool {
    line.match_indices(flag).any(|(at, _)| {
        line[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !token_char(before))
            && line[at + flag.len()..]
                .chars()
                .next()
                .is_none_or(|after| !token_char(after))
    })
}

fn invokes_velnor_ci(line: &str) -> bool {
    line.contains("velnor-ci") || line.contains("VELNOR_EXEC")
}

fn text_carries_test_only_flag(text: &str) -> bool {
    text.lines().any(|line| {
        TEST_ONLY_FLAGS
            .iter()
            .any(|flag| has_flag_token(line, flag))
    })
}

fn source_carries_test_only_flag(text: &str) -> bool {
    text.lines().any(|line| {
        invokes_velnor_ci(line)
            && TEST_ONLY_FLAGS
                .iter()
                .any(|flag| has_flag_token(line, flag))
    })
}

fn carries_test_only_flag(path: &Path, text: &str) -> bool {
    if path.extension().is_some_and(|extension| extension == "rs") {
        source_carries_test_only_flag(text)
    } else {
        text_carries_test_only_flag(text)
    }
}

fn leaks<'a>(texts: impl IntoIterator<Item = (String, &'a str)>) -> Vec<String> {
    texts
        .into_iter()
        .filter(|(_, text)| text_carries_test_only_flag(text))
        .map(|(origin, _)| origin)
        .collect()
}

#[test]
fn a_workflow_carries_a_test_only_flag_wherever_the_token_stands() {
    for flag in TEST_ONLY_FLAGS {
        assert!(text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch {flag} /tmp"
        )));
        assert!(text_carries_test_only_flag(&format!(
            "        run: \"$VELNOR_CI_BIN\" fetch {flag} /tmp"
        )));
        assert!(text_carries_test_only_flag(&format!(
            "        run: \"$VELNOR_HELPER\" fetch {flag} /tmp"
        )));
        assert!(text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch \\\n          {flag} \"$X\""
        )));
        assert!(!text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch {flag}-dir /tmp"
        )));
        assert!(!text_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch x{flag} /tmp"
        )));
    }
    assert!(!text_carries_test_only_flag(
        "useradd --no-create-home --home-dir {HOME} velnor-job"
    ));
}

#[test]
fn a_rust_source_carries_a_test_only_flag_only_in_a_velnor_ci_command() {
    for flag in TEST_ONLY_FLAGS {
        assert!(source_carries_test_only_flag(&format!(
            "velnor-ci fetch {flag} /tmp"
        )));
        assert!(source_carries_test_only_flag(&format!(
            ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml {flag} /tmp"
        )));
        assert!(!source_carries_test_only_flag(&format!(
            "velnor-ci fetch {flag}-dir /tmp"
        )));
        assert!(!source_carries_test_only_flag(&format!(
            "bwrap {flag} /tmp"
        )));
        assert!(!source_carries_test_only_flag(&format!(
            ".args([\"{flag}\", \"/tmp\"])"
        )));
    }
    assert!(!source_carries_test_only_flag(
        "useradd --no-create-home --home-dir {HOME} velnor-job"
    ));
    assert!(!source_carries_test_only_flag(
        "velnor-ci prose: find cargo through the runner tool directories only"
    ));
}

#[test]
fn the_flag_predicate_is_chosen_by_file_type() {
    let bare = "run: prog --home /tmp";
    let in_command = format!("run: velnor-ci fetch {} /tmp", TEST_ONLY_FLAGS[2]);
    let cases = [
        (".github/workflows/ci.yml", bare, true),
        (
            "generator/samples/x/expected/.github/workflows/release.yaml",
            bare,
            true,
        ),
        (".github/dependabot.yml", bare, true),
        ("generator/samples/x/view/ci/pipeline.yaml", bare, true),
        ("generator/samples/x/view/scripts/run.sh", bare, true),
        ("generator/samples/x/view/README.md", bare, true),
        ("generator/samples/x/view/crates/a/src/cli.rs", bare, false),
        (
            "generator/samples/x/view/crates/a/src/cli.rs",
            &in_command,
            true,
        ),
        (
            "generator/samples/x/view/ci/pipeline.yaml",
            "run: prog --home-dir /tmp",
            false,
        ),
    ];
    for (path, text, expected) in cases {
        assert_eq!(
            carries_test_only_flag(Path::new(path), text),
            expected,
            "{path}: {text}"
        );
    }
}

#[test]
fn no_rendered_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let mut found = Vec::new();
    for sample in sample_dirs(&samples())? {
        let (files, _) = expected_with_notes(&load(&sample)?)?;
        found.extend(leaks(files.iter().map(|(path, text)| {
            (
                format!("{} renders {path}", sample.display()),
                text.as_str(),
            )
        })));
    }
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}

#[test]
fn no_private_sources_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let mut found = Vec::new();
    let mut fetched = false;
    for shape in ["one-job", "lint-test", "groups"] {
        let repo = private_repo(
            &["Cargo.toml"],
            &format!("shape = '{shape}'\n{SECTION}"),
            "0.1.112",
        )?;
        let text = workflow(&repo)?;
        fetched |= text.contains("fetch --manifest-path");
        found.extend(leaks([(
            format!("{shape} renders rust-ci.yml"),
            text.as_str(),
        )]));
    }
    let binary = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
    let mut release = release_view(&[APP], Some(binary))?;
    release.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{SECTION}").into_bytes(),
    );
    release.files.insert(
        LOCK_PATH,
        LOCK.replace("0.1.81", APP_MINT_FLOOR).into_bytes(),
    );
    let files = expected_files(&release)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    assert!(
        text.contains("fetch --manifest-path"),
        "no private release fetch"
    );
    assert!(fetched, "no shape rendered a private fetch step");
    found.extend(leaks(files.iter().map(|(path, text)| {
        (format!("release renders {path}"), text.as_str())
    })));
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}

mod io;
