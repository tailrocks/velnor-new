// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Output};

use crate::io::Repo;
use crate::secret_scan::{fill, shaped};

fn scan(repo: &Repo, allow: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command.arg("scan-secrets");
    for path in allow {
        command.args(["--allow", path]);
    }
    command
        .current_dir(repo.root())
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_committed_key_fails_the_scan_with_its_file_and_line_and_never_prints_the_value() {
    let repo = Repo::new("scan-secrets-fails");
    let key = shaped("cak", 22, 43);
    let token = shaped("cat", 22, 43);
    repo.write_all(&[
        ("src/config.txt", &format!("first\nsecond\nkey = {key}\n")),
        ("docs/notes.md", &format!("token: {token}\n")),
        ("src/clean.txt", "nothing here\n"),
    ]);
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(1));
    let report = stderr(&output);
    assert!(
        report.contains("match src/config.txt:3: cak_ key"),
        "{report}"
    );
    assert!(
        report.contains("match docs/notes.md:1: cat_ access token"),
        "{report}"
    );
    assert!(!report.contains("clean.txt"), "{report}");
    for secret in [&key, &token, &fill(43), &fill(22)] {
        assert!(!report.contains(secret.as_str()) && !stdout(&output).contains(secret.as_str()));
    }
}

#[test]
fn a_tree_with_only_near_misses_passes() {
    let repo = Repo::new("scan-secrets-passes");
    repo.write_all(&[
        (
            "a.txt",
            &format!("{}\n{}\n", shaped("cak", 21, 43), shaped("cat", 22, 42)),
        ),
        ("b.txt", &format!("{}\n", shaped("cbk", 22, 43))),
    ]);
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(stdout(&output).contains("no key pattern found"));
}

#[test]
fn an_allowed_folder_or_file_is_skipped_and_nothing_next_to_it_is() {
    let repo = Repo::new("scan-secrets-allow");
    let key = shaped("cak", 22, 43);
    repo.write_all(&[
        ("fixtures/deep/key.txt", &key),
        ("fixtures/other.txt", &key),
        ("fixtures-extra/key.txt", &key),
        ("single.txt", &key),
    ]);
    repo.commit();
    let output = scan(&repo, &["fixtures/", "single.txt"]);
    assert_eq!(output.status.code(), Some(1));
    let report = stderr(&output);
    assert!(
        report.contains("match fixtures-extra/key.txt:1:"),
        "{report}"
    );
    assert!(!report.contains("match fixtures/"), "{report}");
    assert!(!report.contains("match single.txt"), "{report}");
    let output = scan(&repo, &["fixtures", "single.txt", "fixtures-extra"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn an_allow_entry_that_is_not_a_plain_repository_path_is_refused() {
    let repo = Repo::new("scan-secrets-bad-allow");
    repo.write("a.txt", "clean\n");
    repo.commit();
    for entry in [".", "..", "../x", "a/../b", "*", "fixtures/**", "/abs", ""] {
        let output = scan(&repo, &[entry]);
        assert_eq!(output.status.code(), Some(1), "{entry:?}");
        assert!(
            stderr(&output).contains("is not a repository path"),
            "{entry:?}"
        );
    }
}
