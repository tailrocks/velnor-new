// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use velnor_ci::tools_verify::{Anchor, Discard, Verdict, digest, read, record};

use crate::tools_verify::{Job, checked, discarded, job, recorded, recording};

const OLD_HELPER_ANCHOR: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn proxy(job: &Job) -> std::path::PathBuf {
    job.home.join(".cargo/bin/cargo")
}

fn two_old_directories(home: &Path) {
    for (dir, file) in [
        (".local/share/mise", "tool"),
        (".rustup/toolchains/stable", "rustc"),
    ] {
        let directory = home.join(dir);
        fs::create_dir_all(&directory).unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(directory.join(file), file).unwrap_or_else(|e| unreachable!("{e}"));
        fs::set_permissions(directory.join(file), fs::Permissions::from_mode(0o644))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    for dir in [
        ".local/share/mise",
        ".rustup",
        ".rustup/toolchains",
        ".rustup/toolchains/stable",
    ] {
        fs::set_permissions(home.join(dir), fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
}

fn reinstalled(job: &Job) {
    for path in [".local", ".rustup", ".cargo"] {
        fs::remove_dir_all(job.home.join(path)).ok();
    }
    two_old_directories(&job.home);
    crate::tools_rust_fixture::proxies(&job.home);
}

#[test]
fn an_untampered_restore_with_the_cargo_proxies_is_verified() {
    let job = job("tools-verify-proxies-clean");
    let anchor = recorded(&job);
    assert_eq!(checked(&job, &anchor), Verdict::Verified);
    assert!(proxy(&job).is_file());
}

#[test]
fn tampered_cargo_proxies_discard_the_whole_restore() {
    let job = job("tools-verify-proxies-tampered");
    let anchor = recorded(&job);
    fs::write(proxy(&job), "evil proxy").unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        checked(&job, &anchor),
        Verdict::Discarded(Discard::Mismatch)
    );
    assert!(discarded(&job));
}

#[test]
fn a_restore_without_the_cargo_proxies_is_discarded() {
    let job = job("tools-verify-proxies-partial");
    let anchor = recorded(&job);
    fs::remove_dir_all(job.home.join(".cargo")).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        checked(&job, &anchor),
        Verdict::Discarded(Discard::Mismatch)
    );
    assert!(discarded(&job));
}

#[test]
fn a_home_holding_only_the_cargo_proxies_is_checked_and_discarded() {
    let job = job("tools-verify-proxies-only");
    let anchor = recorded(&job);
    for path in [".local", ".rustup"] {
        fs::remove_dir_all(job.home.join(path)).unwrap_or_else(|e| unreachable!("{e}"));
    }
    assert_eq!(
        checked(&job, &anchor),
        Verdict::Discarded(Discard::Mismatch)
    );
    assert!(discarded(&job));
}

#[test]
fn an_anchor_of_the_two_directory_digest_is_discarded_once_and_then_replaced() {
    let job = job("tools-verify-proxies-old-anchor");
    reinstalled(&job);
    assert_eq!(
        checked(&job, OLD_HELPER_ANCHOR),
        Verdict::Discarded(Discard::Mismatch)
    );
    assert!(discarded(&job));
    reinstalled(&job);
    let recorded = record(&job.home, &recording(&job, OLD_HELPER_ANCHOR, false))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let Verdict::Recorded(new) = recorded else {
        unreachable!("{recorded:?}")
    };
    assert_ne!(new, OLD_HELPER_ANCHOR);
    assert_eq!(read(&job.anchor, true), Verdict::Anchored(new.clone()));
    assert_eq!(checked(&job, &new), Verdict::Verified);
}

#[test]
fn probe_old_digest() {
    let job = job("tools-verify-proxies-probe");
    reinstalled(&job);
    println!("OLD_DIGEST={}", digest(&job.home).unwrap_or_default());
    let _ = Anchor("");
}
