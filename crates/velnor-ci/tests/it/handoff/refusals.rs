// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Cursor;

use velnor_ci::handoff_crypto::{CHUNK, HEADER, seal_stream};

use super::world::{
    OTHER_SEED, SIGNING_SEED, TestResult, copy_zip, recipients, resign, stderr, unzip,
};
use super::{Fixture, assert_untouched, asset_argument, fixture};
use crate::handoff::server::RUN;

fn sealed_copy(f: &Fixture) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    f.sealed()?;
    let zip = f
        .world
        .server
        .artifact("velnor-sources-test-a-1")
        .ok_or("no copy")?;
    Ok(unzip(&zip, "sources.sealed"))
}

fn assert_refusal(message: &str, wanted: &str) {
    let line = message
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("");
    assert_eq!(line.strip_prefix("velnor-ci: "), Some(wanted), "{message}");
}

fn refused(f: &Fixture, zip: Vec<u8>, wanted: &str) -> TestResult {
    f.world.server.put_artifact("velnor-sources-test-a-1", zip);
    let output = f.open_a()?;
    assert!(!output.status.success(), "{output:?}");
    assert_refusal(&stderr(&output), wanted);
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&f.a);
    Ok(())
}

pub(super) fn signed_for_a(sealed: &[u8]) -> Vec<u8> {
    copy_zip(sealed, &resign(sealed, SIGNING_SEED, "test-a", RUN, 1))
}

#[test]
fn handoff_a_forged_copy_with_a_bad_signature_extracts_nothing() -> TestResult {
    let f = fixture("handoff-bad-signature")?;
    let sealed = sealed_copy(&f)?;
    let forged = copy_zip(&sealed, &resign(&sealed, OTHER_SEED, "test-a", RUN, 1));
    refused(
        &f,
        forged,
        "the signature does not verify for this job, attempt and run",
    )
}

#[test]
fn handoff_a_signature_over_another_run_or_attempt_is_refused() -> TestResult {
    let f = fixture("handoff-other-tuple")?;
    let sealed = sealed_copy(&f)?;
    for (index, (run, attempt)) in [(RUN + 1, 1), (RUN, 2)].into_iter().enumerate() {
        if index > 0 {
            f.world.keygen(&f.a)?;
        }
        let signature = resign(&sealed, SIGNING_SEED, "test-a", run, attempt);
        refused(
            &f,
            copy_zip(&sealed, &signature),
            "the signature does not verify for this job, attempt and run",
        )?;
    }
    Ok(())
}

#[test]
fn handoff_a_copy_signed_for_another_job_is_refused_and_a_copy_for_another_key_does_not_decrypt()
-> TestResult {
    let f = fixture("handoff-other-job")?;
    let b = f.world.job("test-b")?;
    f.world.keygen(&b)?;
    let sealed = sealed_copy(&f)?;
    let for_a = f
        .world
        .server
        .artifact("velnor-sources-test-a-1")
        .ok_or("no copy")?;
    f.world
        .server
        .put_artifact("velnor-sources-test-b-1", for_a);
    let output = f.world.open(&b, "test-b", &["--asset", &f.asset])?;
    assert!(!output.status.success());
    assert_refusal(
        &stderr(&output),
        "the signature does not verify for this job, attempt and run",
    );
    assert!(!b.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&b);
    f.world.keygen(&b)?;
    let signed_for_b = copy_zip(&sealed, &resign(&sealed, SIGNING_SEED, "test-b", RUN, 1));
    f.world
        .server
        .put_artifact("velnor-sources-test-b-1", signed_for_b);
    let output = f.world.open(&b, "test-b", &["--asset", &f.asset])?;
    assert!(!output.status.success());
    assert_refusal(
        &stderr(&output),
        "the sealed bundle is damaged: the sealed file does not decrypt with this key or was changed",
    );
    assert!(!b.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&b);
    Ok(())
}

#[test]
fn handoff_one_flipped_byte_and_a_truncated_file_leave_nothing() -> TestResult {
    let f = fixture("handoff-damaged-flipped")?;
    let sealed = sealed_copy(&f)?;
    let mut flipped = sealed.clone();
    flipped[HEADER.len() + 32 + 10] ^= 1;
    refused(
        &f,
        signed_for_a(&flipped),
        "the sealed bundle is damaged: the sealed file does not decrypt with this key or was changed",
    )?;

    let f = fixture("handoff-damaged-boundary")?;
    let sealed = sealed_copy(&f)?;
    let boundary = HEADER.len() + 32 + CHUNK + 16;
    assert!(
        sealed.len() > boundary + 16,
        "the bundle must span several chunks"
    );
    refused(
        &f,
        signed_for_a(&sealed[..boundary]),
        "the sealed bundle is damaged: the sealed file does not decrypt with this key or was changed",
    )?;

    let f = fixture("handoff-damaged-truncated")?;
    let sealed = sealed_copy(&f)?;
    refused(
        &f,
        signed_for_a(&sealed[..sealed.len() - 20]),
        "the sealed bundle is damaged: the sealed file does not decrypt with this key or was changed",
    )
}

fn crafted(
    f: &Fixture,
    build: impl FnOnce(&mut tar::Builder<Vec<u8>>),
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let public = f.public;
    let mut builder = tar::Builder::new(Vec::new());
    build(&mut builder);
    let archive = builder.into_inner()?;
    let mut sealed = Vec::new();
    seal_stream(&public, Cursor::new(archive), &mut sealed)?;
    Ok(sealed)
}

fn entry(
    builder: &mut tar::Builder<Vec<u8>>,
    name: &[u8],
    kind: tar::EntryType,
    link: Option<&str>,
) {
    let mut header = tar::Header::new_gnu();
    header.as_old_mut().name[..name.len()].copy_from_slice(name);
    header.set_entry_type(kind);
    header.set_size(0);
    header.set_mode(0o644);
    if let Some(link) = link {
        header
            .set_link_name(link)
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    header.set_cksum();
    builder
        .append(&header, std::io::empty())
        .unwrap_or_else(|e| unreachable!("{e}"));
}

#[test]
fn handoff_a_symbolic_link_entry_and_a_parent_entry_are_refused_before_anything_lands() -> TestResult
{
    let f = fixture("handoff-hostile-entries")?;
    f.sealed()?;
    let link = crafted(&f, |builder| {
        entry(builder, b"git/db/dep-1/HEAD", tar::EntryType::Regular, None);
        entry(
            builder,
            b"git/db/dep-1/link",
            tar::EntryType::Symlink,
            Some("/etc"),
        );
    })?;
    refused(
        &f,
        signed_for_a(&link),
        "the sealed bundle holds a link, device file or other entry that is not a regular file or directory",
    )?;

    let f = fixture("handoff-parent-entry")?;
    let parent = crafted(&f, |builder| {
        entry(builder, b"git/db/dep-1/HEAD", tar::EntryType::Regular, None);
        entry(builder, b"git/db/../evil", tar::EntryType::Regular, None);
    })?;
    refused(
        &f,
        signed_for_a(&parent),
        "the sealed bundle holds a path part \"..\"",
    )
}

#[test]
fn handoff_a_declared_asset_the_bundle_lacks_is_refused_and_leaves_git_db_alone() -> TestResult {
    let f = fixture("handoff-asset-missing")?;
    let output = f.world.seal(
        &f.sealer,
        &recipients(&[("test-a", "test-a", 30, &[])]),
        &[],
    )?;
    assert!(output.status.success(), "{}", stderr(&output));
    let opened = f.open_a()?;
    assert!(!opened.status.success());
    assert_refusal(
        &stderr(&opened),
        "the sealed bundle lacks the declared asset tool.bin",
    );
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_an_asset_with_the_wrong_digest_is_refused_and_leaves_git_db_alone() -> TestResult {
    let f = fixture("handoff-asset-digest")?;
    f.sealed()?;
    let wrong = asset_argument(&"0".repeat(64));
    let output = f.world.open(&f.a, "test-a", &["--asset", &wrong])?;
    assert!(!output.status.success());
    let message = stderr(&output);
    assert_refusal(
        &message,
        &format!(
            "acme/lib v1 tool.bin has sha256 {}, and the configuration requires {}",
            super::world::sha256(super::ASSET_BYTES),
            "0".repeat(64)
        ),
    );
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_a_bundle_from_an_older_producer_with_registry_src_opens_without_installing_it()
-> TestResult {
    let f = fixture("handoff-older-producer")?;
    f.sealed()?;
    let older = crafted(&f, |builder| {
        entry(builder, b"git/db/dep-1/HEAD", tar::EntryType::Regular, None);
        entry(
            builder,
            b"registry/src/idx/dep-1-1/lib.rs",
            tar::EntryType::Regular,
            None,
        );
    })?;
    f.world
        .server
        .put_artifact("velnor-sources-test-a-1", signed_for_a(&older));
    let output = f.world.open(&f.a, "test-a", &[])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.a.cargo().join("git/db/dep-1/HEAD").is_file());
    assert!(!f.a.cargo().join("registry/src").exists());
    Ok(())
}

#[test]
fn handoff_a_linked_registry_directory_is_refused_and_nothing_is_installed() -> TestResult {
    let f = fixture("handoff-linked-registry")?;
    f.sealed()?;
    let elsewhere = f.a.dir.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("cache"))?;
    std::fs::create_dir_all(f.a.cargo())?;
    std::os::unix::fs::symlink(&elsewhere, f.a.cargo().join("registry"))?;
    let output = f.open_a()?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("registry is a symbolic link or not a directory"),
        "{}",
        stderr(&output)
    );
    assert!(elsewhere.join("cache").read_dir()?.next().is_none());
    assert!(!f.a.cargo().join("git").exists());
    assert!(!f.a.work().join("vendor").exists());
    Ok(())
}
