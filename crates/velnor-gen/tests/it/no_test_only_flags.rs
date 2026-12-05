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

const SANDBOX_HOME_ARGUMENT: &str = "\n            .args([\"--gid\", &self.user.1.to_string()])\n            .args([\"--home\", &self.user.2])\n            .arg(\"--work-dir\")\n";

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn leaks<'a>(texts: impl IntoIterator<Item = (String, &'a str)>) -> Vec<String> {
    texts
        .into_iter()
        .filter(|(_, text)| TEST_ONLY_FLAGS.iter().any(|flag| text.contains(flag)))
        .map(|(origin, _)| origin)
        .collect()
}

fn checked_in_sample_leaks(path: &Path, text: &str) -> Vec<String> {
    let occurrences = TEST_ONLY_FLAGS.iter().map(|flag| text.matches(flag).count()).sum::<usize>();
    if occurrences == 0 || occurrences == 1 && recorded_source_occurrence(path, text) {
        return Vec::new();
    }
    vec![path.display().to_string()]
}

fn recorded_source_occurrence(path: &Path, text: &str) -> bool {
    let view = samples().join("velnor-new/view");
    if path == view.join("crates/velnor-ci/src/cli.rs") {
        return text
            .split_once("\n    pub no_fixed_toolchain: bool,")
            .and_then(|(before, _)| before.rsplit_once("\n    #[arg(\n"))
            .is_some_and(|(_, attribute)| {
                let mut lines = attribute.lines();
                lines.next() == Some("        long,")
                    && lines.next() == Some("        hide = true,")
                    && lines.next().is_some_and(|line| {
                        line.starts_with("        requires = \"") && line.ends_with("\",")
                    })
                    && lines.next().is_some_and(|line| {
                        line.starts_with("        help = \"") && line.contains(TEST_ONLY_FLAGS[1])
                    })
                    && lines.next() == Some("    )]")
                    && lines.next().is_none()
            });
    }
    if path == view.join("crates/velnor-runner/tests/sandbox_live/support.rs") {
        return text.matches(SANDBOX_HOME_ARGUMENT).count() == 1;
    }
    path == view.join("crates/velnor-runner-host/tests/rust_runner_public/user.rs")
        && text
            .split_once("\nfn rust_runner_creates_the_job_user_once_and_returns_it() -> Check {")
            .and_then(|(_, after)| after.split_once("\n}\n"))
            .and_then(|(body, _)| {
                body.split_once("\n    assert!(\n        line.ends_with(&format!(\n")
            })
            .and_then(|(_, assertion)| assertion.split_once("\n        )),\n"))
            .is_some_and(|(format, _)| {
                !format.contains('\n')
                    && format.trim_start().starts_with('"')
                    && format.contains(TEST_ONLY_FLAGS[2])
            })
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
        if path.starts_with(samples()) {
            found.extend(checked_in_sample_leaks(&path, &text));
        } else {
            found.extend(leaks([(path.display().to_string(), text.as_str())]));
        }
    }
    assert!(found.is_empty(), "{found:?}");
    Ok(())
}
