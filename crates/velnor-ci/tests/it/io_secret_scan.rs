// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::process::{Command, Output};

use crate::io::Repo;
use crate::secret_scan::{fill, shaped};

const BIG_FILE: u64 = (32 << 20) + 1;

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

#[test]
fn an_untracked_and_an_ignored_file_holding_a_key_are_not_scanned() {
    let repo = Repo::new("scan-secrets-untracked");
    repo.write_unstaged("a.txt", "clean\n");
    repo.git(&["add", "a.txt"]);
    repo.commit();
    repo.write_unstaged("untracked.txt", &shaped("cak", 22, 43));
    repo.write_unstaged("target/ignored.txt", &shaped("cat", 22, 43));
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert!(
        stdout(&output).contains("1 files scanned"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn a_tracked_symlink_to_a_key_outside_the_repository_is_not_followed() {
    let outside = Repo::new("scan-secrets-outside");
    outside.write_unstaged("key.txt", &shaped("cak", 22, 43));
    let repo = Repo::new("scan-secrets-symlink");
    repo.write("a.txt", "clean\n");
    symlink(outside.root().join("key.txt"), repo.root().join("link.txt"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    repo.git(&["add", "--all"]);
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn a_tracked_file_missing_from_the_checkout_fails_the_scan() {
    let repo = Repo::new("scan-secrets-missing");
    repo.write_all(&[("a.txt", "clean\n"), ("gone.txt", "clean\n")]);
    repo.commit();
    fs::remove_file(repo.root().join("gone.txt")).unwrap_or_else(|e| unreachable!("{e}"));
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("cannot read gone.txt to scan it"),
        "{}",
        stderr(&output)
    );
    assert_eq!(scan(&repo, &["gone.txt"]).status.code(), Some(0));
}

#[test]
fn a_file_over_the_size_limit_fails_the_scan_until_its_path_is_allowed() {
    let repo = Repo::new("scan-secrets-big");
    repo.write("a.txt", "clean\n");
    repo.write_unstaged("big.bin", "");
    fs::OpenOptions::new()
        .write(true)
        .open(repo.root().join("big.bin"))
        .and_then(|file| file.set_len(BIG_FILE))
        .unwrap_or_else(|e| unreachable!("{e}"));
    repo.git(&["add", "--all"]);
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("big.bin is larger than"),
        "{}",
        stderr(&output)
    );
    let output = scan(&repo, &["big.bin"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
}

#[test]
fn a_tracked_path_that_is_not_a_plain_repository_path_is_still_scanned() {
    let repo = Repo::new("scan-secrets-odd-paths");
    let key = shaped("cak", 22, 43);
    repo.write_all(&[
        ("clean\\name.txt", "clean\n"),
        ("back\\slash.txt", &key),
        ("line\nbreak.txt", &key),
    ]);
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(1));
    let report = stderr(&output);
    assert!(
        report.contains("match back\\slash.txt:1: cak_ key"),
        "{report}"
    );
    assert!(
        report.contains("match line?break.txt:1: cak_ key"),
        "{report}"
    );
    assert!(!report.contains("clean"), "{report}");
    assert!(!report.contains(&key), "{report}");
}

#[test]
fn a_file_named_with_a_key_is_a_match_and_its_name_is_never_printed() {
    let repo = Repo::new("scan-secrets-key-name");
    let token = shaped("cat", 22, 43);
    repo.write(&format!("keys/{token}.txt"), "clean\n");
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(1));
    let report = stderr(&output);
    assert!(
        report.contains(
            "match <path withheld: it holds a key pattern>: cat_ access token in the file name"
        ),
        "{report}"
    );
    assert!(
        !report.contains(&token) && !report.contains(&fill(22)),
        "{report}"
    );
}

#[test]
fn a_key_in_a_file_that_is_not_utf8_fails_the_scan() {
    let repo = Repo::new("scan-secrets-binary");
    let mut bytes = vec![0xff, 0xfe, 0x00, b'\n'];
    bytes.extend_from_slice(shaped("cat", 22, 43).as_bytes());
    fs::write(repo.root().join("blob.bin"), bytes).unwrap_or_else(|e| unreachable!("{e}"));
    repo.git(&["add", "--all"]);
    repo.commit();
    let output = scan(&repo, &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("match blob.bin:2: cat_ access token"),
        "{}",
        stderr(&output)
    );
}
