// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::io_repository_checks_support::{Repository, report, steps};

const GIT: &str = "git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false";

fn record_and_verify() -> Result<(Option<String>, String), Box<dyn std::error::Error>> {
    let steps = steps()?;
    let record = steps
        .iter()
        .find(|step| step["name"].as_str().is_some_and(|name| name.starts_with("Record")))
        .and_then(|step| step["run"].as_str())
        .map(str::to_owned);
    let verify = steps.last().and_then(|step| step["run"].as_str()).ok_or("the last step has no run")?.to_owned();
    Ok((record, verify))
}

fn after(tamper: &str) -> Result<(i32, String), Box<dyn std::error::Error>> {
    let (record, verify) = record_and_verify()?;
    let repository = Repository::new("tamper")?;
    repository.write("target/debug/build.o", "object")?;
    if let Some(record) = record {
        let recorded = repository.check(&record)?;
        assert_eq!(recorded.status.code(), Some(0), "the record step must pass on a clean tree: {}", report(&recorded));
    }
    if !tamper.is_empty() {
        let output = repository.check(tamper)?;
        assert_eq!(output.status.code(), Some(0), "the tamper script itself must run: {}", report(&output));
    }
    let output = repository.check(&verify)?;
    Ok((output.status.code().unwrap_or(-1), report(&output)))
}

#[test]
fn a_clean_tree_with_a_target_directory_passes_after_the_record_step() -> TestResult {
    let (code, shown) = after("")?;
    assert_eq!((code, shown.as_str()), (0, ""), "expected a clean pass");
    Ok(())
}

#[test]
fn a_test_that_hides_its_change_from_git_status_is_reported() -> TestResult {
    let mut accepted = Vec::new();
    for (kind, tamper) in [
        ("commits its change", format!("echo changed > README.md && {GIT} commit -q -a -m tamper")),
        ("amends the baseline commit", format!("{GIT} commit -q --amend -m other")),
        ("commits a new file", format!("echo x > new.txt && {GIT} add new.txt && {GIT} commit -q -m new")),
        ("marks a modified file assume-unchanged", "git update-index --assume-unchanged README.md && echo changed > README.md".to_owned()),
        ("marks a modified file skip-worktree", "git update-index --skip-worktree README.md && echo changed > README.md".to_owned()),
        ("marks a deleted file assume-unchanged", "git update-index --assume-unchanged README.md && rm README.md".to_owned()),
    ] {
        let (code, shown) = after(&tamper)?;
        if code != 1 {
            accepted.push(format!("{kind}: expected exit 1, got {code}: {shown:?}"));
        }
    }
    assert!(accepted.is_empty(), "{} tampering tests pass the check:\n{}", accepted.len(), accepted.join("\n"));
    Ok(())
}

#[test]
fn the_failure_names_what_changed() -> TestResult {
    let (code, shown) = after("git update-index --assume-unchanged README.md && echo changed > README.md")?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("README.md"), "the failure must name README.md:\n{shown}");
    let (code, shown) = after(&format!("echo changed > README.md && {GIT} commit -q -a -m tamper"))?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("HEAD"), "the failure must name HEAD:\n{shown}");
    Ok(())
}
