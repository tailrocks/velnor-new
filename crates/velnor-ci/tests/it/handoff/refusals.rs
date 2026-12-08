// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Cursor;

use velnor_ci::handoff_crypto::{CHUNK, HEADER, seal_stream};

use super::world::{
    OTHER_SEED, SIGNING_SEED, TestResult, copy_zip, recipients, resign, stderr, unzip, zip_of,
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
    let message = stderr(&output);
    assert_refusal(&message, wanted);
    assert_untouched(&f.a);
    Ok(())
}

fn refused_before_signature(f: &Fixture, zip: Vec<u8>, wanted: &str) -> TestResult {
    f.world.server.put_artifact("velnor-sources-test-a-1", zip);
    let output = f.open_a()?;
    let message = stderr(&output);
    assert!(!output.status.success(), "{output:?}");
    assert_refusal(&message, wanted);
    assert!(!message.contains("signature does not verify"), "{message}");
    assert_untouched(&f.a);
    Ok(())
}

fn signed_for_a(sealed: &[u8]) -> Vec<u8> {
    copy_zip(sealed, &resign(sealed, SIGNING_SEED, "test-a", RUN, 1))
}

fn invalidly_signed_copy(sealed: &[u8]) -> Vec<u8> {
    copy_zip(sealed, &resign(sealed, OTHER_SEED, "test-a", RUN, 1))
}

fn eocd_position(zip: &[u8]) -> usize {
    zip.windows(4)
        .rposition(|window| window == [0x50, 0x4b, 0x05, 0x06])
        .unwrap_or_else(|| unreachable!())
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
    for (run, attempt) in [(RUN + 1, 1), (RUN, 2)] {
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
    assert!(
        stderr(&output).contains("signature does not verify"),
        "{}",
        stderr(&output)
    );
    assert_untouched(&b);
    let signed_for_b = copy_zip(&sealed, &resign(&sealed, SIGNING_SEED, "test-b", RUN, 1));
    f.world
        .server
        .put_artifact("velnor-sources-test-b-1", signed_for_b);
    let output = f.world.open(&b, "test-b", &["--asset", &f.asset])?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("does not decrypt"),
        "{}",
        stderr(&output)
    );
    assert_untouched(&b);
    Ok(())
}

#[test]
fn handoff_one_flipped_byte_and_a_truncated_file_leave_nothing() -> TestResult {
    let f = fixture("handoff-damaged")?;
    let sealed = sealed_copy(&f)?;
    let mut flipped = sealed.clone();
    flipped[HEADER.len() + 32 + 10] ^= 1;
    refused(
        &f,
        signed_for_a(&flipped),
        "the sealed bundle is damaged: the sealed file does not decrypt with this key or was changed",
    )?;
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
    assert!(
        stderr(&opened).contains("lacks the declared asset"),
        "{}",
        stderr(&opened)
    );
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
    assert!(stderr(&output).contains("sha256"), "{}", stderr(&output));
    assert_untouched(&f.a);
    Ok(())
}

#[test]
fn handoff_a_zip_with_too_many_entries_is_refused_before_the_signature_is_checked() -> TestResult {
    let f = fixture("handoff-zip-entries")?;
    let sealed = sealed_copy(&f)?;
    let forged = resign(&sealed, OTHER_SEED, "test-a", RUN, 1);
    let crowded = zip_of(&[
        ("sources.sealed", &sealed),
        ("sources.sig", &forged),
        ("extra", b"x"),
    ]);
    refused_before_signature(
        &f,
        crowded,
        "the sealed copy zip has 3 entries; at most 2 are allowed",
    )
}

#[test]
fn handoff_a_zip64_locator_is_refused_before_the_signature_is_checked() -> TestResult {
    let f = fixture("handoff-zip64-locator")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let eocd = eocd_position(&zip);
    let mut locator = [0; 20];
    locator[..4].copy_from_slice(&[0x50, 0x4b, 0x06, 0x07]);
    zip.splice(eocd..eocd, locator);
    refused_before_signature(
        &f,
        zip,
        "the sealed copy zip has invalid ZIP64 locator values",
    )
}

#[test]
fn handoff_a_zip_with_a_zip64_entry_count_is_refused_before_the_signature_is_checked() -> TestResult
{
    let f = fixture("handoff-zip64-count")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let eocd = eocd_position(&zip);
    zip[eocd + 10..eocd + 12].copy_from_slice(&u16::MAX.to_le_bytes());
    refused_before_signature(
        &f,
        zip,
        "the sealed copy zip has ZIP64 fields without a ZIP64 locator",
    )
}

#[test]
fn handoff_a_multi_disk_zip_is_refused_before_the_signature_is_checked() -> TestResult {
    let f = fixture("handoff-multi-disk-zip")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let eocd = eocd_position(&zip);
    zip[eocd + 4..eocd + 6].copy_from_slice(&1_u16.to_le_bytes());
    refused_before_signature(&f, zip, "the sealed copy zip is multi-disk")
}

#[test]
fn handoff_a_zip_with_too_many_declared_entries_is_refused_before_the_signature_is_checked()
-> TestResult {
    let f = fixture("handoff-zip-declared-entries")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let eocd = eocd_position(&zip);
    for offset in [8, 10] {
        zip[eocd + offset..eocd + offset + 2].copy_from_slice(&3_u16.to_le_bytes());
    }
    refused_before_signature(
        &f,
        zip,
        "the sealed copy zip has 3 entries; at most 2 are allowed",
    )
}

#[test]
fn handoff_a_zip_directory_past_the_eocd_is_refused_before_the_signature_is_checked() -> TestResult
{
    let f = fixture("handoff-zip-directory-past-eocd")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let eocd = eocd_position(&zip);
    zip[eocd + 12..eocd + 16].copy_from_slice(&1_u32.to_le_bytes());
    zip[eocd + 16..eocd + 20].copy_from_slice(&u32::try_from(eocd)?.to_le_bytes());
    refused_before_signature(
        &f,
        zip,
        "the sealed copy zip directory extends past the end-of-central-directory record",
    )
}

#[test]
fn handoff_a_forged_eocd_in_the_zip_comment_is_refused_before_signature_verification() -> TestResult
{
    let f = fixture("handoff-forged-eocd-comment")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let actual_eocd = eocd_position(&zip);
    let forged = [
        0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    zip[actual_eocd + 20..actual_eocd + 22]
        .copy_from_slice(&u16::try_from(forged.len())?.to_le_bytes());
    zip.extend_from_slice(&forged);
    refused_before_signature(
        &f,
        zip,
        "the sealed copy has no unique end-of-central-directory record",
    )
}

#[test]
fn handoff_a_zip_directory_offset_without_a_central_file_header_is_refused_before_signature_verification()
-> TestResult {
    let f = fixture("handoff-zip-directory-offset")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    let eocd = eocd_position(&zip);
    zip[eocd + 16..eocd + 20].copy_from_slice(&0_u32.to_le_bytes());
    refused_before_signature(
        &f,
        zip,
        "the sealed copy zip directory does not start with a central-file header",
    )
}

#[test]
fn handoff_a_zip_with_an_oversized_directory_is_refused_before_the_signature_is_checked()
-> TestResult {
    let f = fixture("handoff-zip-directory")?;
    let sealed = sealed_copy(&f)?;
    let forged = resign(&sealed, OTHER_SEED, "test-a", RUN, 1);
    let names: Vec<String> = (0..20_000).map(|index| format!("entry-{index}")).collect();
    let mut files: Vec<(&str, &[u8])> = vec![("sources.sealed", &sealed), ("sources.sig", &forged)];
    files.extend(names.iter().map(|name| (name.as_str(), &[][..])));
    refused_before_signature(
        &f,
        zip_of(&files),
        "the sealed copy zip has 20002 entries; at most 2 are allowed",
    )
}
