use std::fs;
use std::path::{Path, PathBuf};

use velnor_gen::{expected_files, expected_with_notes};
use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::golden::{load, sample_dirs, samples};
use crate::pipeline::workflow;
use crate::private_sources::{SECTION, private_repo};
use crate::release_fixture::{APP, LOCK, release_view};

const TEST_ONLY_FLAGS: [&str; 3] = ["--no-fixed-toolchain", "--trusted-dir", "--home"];

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn token_char(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_')
}

fn has_flag_token(line: &str, flag: &str) -> bool {
    line.match_indices(flag).any(|(at, _)| {
        line[..at].chars().next_back().is_none_or(|before| !token_char(before))
            && line[at + flag.len()..]
                .chars()
                .next()
                .is_none_or(|after| !token_char(after))
    })
}

fn invokes_velnor_ci(line: &str) -> bool {
    line.contains("velnor-ci") || line.contains("VELNOR_EXEC")
}

fn workflow_carries_test_only_flag(text: &str) -> bool {
    text.lines()
        .any(|line| TEST_ONLY_FLAGS.iter().any(|flag| has_flag_token(line, flag)))
}

fn source_carries_test_only_flag(text: &str) -> bool {
    text.lines().any(|line| {
        invokes_velnor_ci(line) && TEST_ONLY_FLAGS.iter().any(|flag| has_flag_token(line, flag))
    })
}

fn is_workflow_yaml(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.contains(".github/workflows/") && (text.ends_with(".yml") || text.ends_with(".yaml"))
}

fn leaks<'a>(texts: impl IntoIterator<Item = (String, &'a str)>) -> Vec<String> {
    texts
        .into_iter()
        .filter(|(_, text)| workflow_carries_test_only_flag(text))
        .map(|(origin, _)| origin)
        .collect()
}

fn files_below(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

#[test]
fn a_workflow_carries_a_test_only_flag_wherever_the_token_stands() {
    for flag in TEST_ONLY_FLAGS {
        assert!(workflow_carries_test_only_flag(&format!("        run: velnor-ci fetch {flag} /tmp")));
        assert!(workflow_carries_test_only_flag(&format!(
            "        run: \"$VELNOR_CI_BIN\" fetch {flag} /tmp"
        )));
        assert!(workflow_carries_test_only_flag(&format!(
            "        run: \"$VELNOR_HELPER\" fetch {flag} /tmp"
        )));
        assert!(workflow_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch \\\n          {flag} \"$X\""
        )));
        assert!(!workflow_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch {flag}-dir /tmp"
        )));
        assert!(!workflow_carries_test_only_flag(&format!(
            "        run: velnor-ci fetch x{flag} /tmp"
        )));
    }
    assert!(!workflow_carries_test_only_flag(
        "useradd --no-create-home --home-dir {HOME} velnor-job"
    ));
}

#[test]
fn a_rust_source_carries_a_test_only_flag_only_in_a_velnor_ci_command() {
    for flag in TEST_ONLY_FLAGS {
        assert!(source_carries_test_only_flag(&format!("velnor-ci fetch {flag} /tmp")));
        assert!(source_carries_test_only_flag(&format!(
            ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml {flag} /tmp"
        )));
        assert!(!source_carries_test_only_flag(&format!("velnor-ci fetch {flag}-dir /tmp")));
        assert!(!source_carries_test_only_flag(&format!("bwrap {flag} /tmp")));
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
fn a_workflow_path_is_told_from_a_source_path_by_its_directory_and_extension() {
    assert!(is_workflow_yaml(Path::new("generator/samples/x/view/.github/workflows/ci.yml")));
    assert!(is_workflow_yaml(Path::new("generator/samples/x/expected/.github/workflows/release.yaml")));
    assert!(!is_workflow_yaml(Path::new("generator/samples/x/view/crates/a/src/cli.rs")));
    assert!(!is_workflow_yaml(Path::new("generator/samples/x/view/.github/dependabot.yml")));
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
            "0.1.88",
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
    release
        .files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", "0.1.88").into_bytes());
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

#[test]
fn no_checked_in_sample_or_workflow_carries_the_test_only_fetch_flags() -> TestResult {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut paths = files_below(&samples())?;
    paths.extend(files_below(&repository.join(".github/workflows"))?);
    assert!(!paths.is_empty(), "nothing to scan");
    let mut found = Vec::new();
    for path in paths {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let flagged = if is_workflow_yaml(&path) {
            workflow_carries_test_only_flag(&text)
        } else {
            source_carries_test_only_flag(&text)
        };
        if flagged {
            found.push(path.display().to_string());
        }
    }
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}
