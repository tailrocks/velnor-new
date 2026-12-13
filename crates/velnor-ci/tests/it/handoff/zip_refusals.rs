// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{Cursor, Write};

use super::refusals::signed_for_a;
use super::world::{OTHER_SEED, TestResult, copy_zip, resign, stderr, unzip, write, zip_of};
use super::{Fixture, assert_untouched, fixture};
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

pub(super) fn refused_before_signature(f: &Fixture, zip: Vec<u8>, wanted: &str) -> TestResult {
    f.world.server.put_artifact("velnor-sources-test-a-1", zip);
    let output = f.open_a()?;
    let message = stderr(&output);
    assert!(!output.status.success(), "{output:?}");
    assert_refusal(&message, wanted);
    assert!(!message.contains("signature does not verify"), "{message}");
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    assert_untouched(&f.a);
    Ok(())
}

fn invalidly_signed_copy(sealed: &[u8]) -> Vec<u8> {
    copy_zip(sealed, &resign(sealed, OTHER_SEED, "test-a", RUN, 1))
}

fn eocd_position(zip: &[u8]) -> usize {
    zip.windows(4)
        .rposition(|window| window == [0x50, 0x4b, 0x05, 0x06])
        .unwrap_or_else(|| unreachable!())
}

fn large_central_directory(zip: &mut Vec<u8>) {
    let field_length = u16::MAX;
    let field_size = usize::from(field_length);
    let mut field = vec![0; field_size];
    field[..2].copy_from_slice(&0xcafe_u16.to_le_bytes());
    field[2..4].copy_from_slice(&(field_length - 4).to_le_bytes());
    let eocd = eocd_position(zip);
    let mut central = usize::try_from(u32::from_le_bytes(
        zip[eocd + 16..eocd + 20].try_into().unwrap_or([0; 4]),
    ))
    .unwrap_or(usize::MAX);
    for _ in 0..2 {
        let name_length = usize::from(u16::from_le_bytes([zip[central + 28], zip[central + 29]]));
        let extra_length = usize::from(u16::from_le_bytes([zip[central + 30], zip[central + 31]]));
        assert_eq!(extra_length, 0);
        let insertion = central + 46 + name_length + extra_length;
        zip[central + 30..central + 32].copy_from_slice(&field_length.to_le_bytes());
        zip.splice(insertion..insertion, field.iter().copied());
        let eocd = eocd_position(zip);
        let directory_size =
            u32::from_le_bytes(zip[eocd + 12..eocd + 16].try_into().unwrap_or([0; 4]));
        zip[eocd + 12..eocd + 16]
            .copy_from_slice(&(directory_size + u32::from(field_length)).to_le_bytes());
        central = insertion + field_size;
    }
}

fn zip64_copy(sealed: &[u8], signature: &[u8]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(true);
    for (name, bytes) in [("sources.sealed", sealed), ("sources.sig", signature)] {
        writer
            .start_file(name, options)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(bytes)
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    let archive = writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner();
    assert!(
        archive
            .windows(4)
            .any(|window| window == [0x01, 0x00, 0x10, 0x00])
    );
    archive
}

#[test]
fn handoff_a_valid_zip64_copy_is_opened_and_installed() -> TestResult {
    let f = fixture("handoff-valid-zip64")?;
    let sealed = sealed_copy(&f)?;
    let signature = unzip(&signed_for_a(&sealed), "sources.sig");
    f.world
        .server
        .put_artifact("velnor-sources-test-a-1", zip64_copy(&sealed, &signature));
    write(
        &f.a.cargo().join("git/db/restored/stale"),
        b"restored by the cache",
    )?;
    write(
        &f.a.cargo().join("registry/cache/idx/old-1.crate"),
        b"restored crate",
    )?;
    write(
        &f.a.cargo().join("registry/src/idx/old-1/lib.rs"),
        b"restored source",
    )?;

    let output = f.open_a()?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    let cargo = f.a.cargo();
    let db = cargo.join("git/db");
    assert!(
        !db.join("restored").exists(),
        "the restored database was replaced"
    );
    assert_eq!(fs::read(db.join("dep-1/HEAD"))?, b"ref: refs/heads/main\n");
    assert_eq!(
        fs::read(db.join("dep-1/objects/pack/big.pack"))?.len(),
        100 * 1024
    );
    assert!(db.join("dep-1/refs/heads").is_dir());
    assert_eq!(
        fs::read(cargo.join("registry/index/idx/.cache/ab/dep-1"))?,
        b"index entry"
    );
    assert_eq!(
        fs::read(cargo.join("registry/cache/idx/dep-1-1.crate"))?,
        b"crate archive"
    );
    assert!(!cargo.join("registry/src").exists());
    assert_eq!(
        fs::read(f.a.work().join("vendor/tool.bin"))?,
        super::ASSET_BYTES
    );
    assert!(!cargo.join("registry/cache/idx/old-1.crate").exists());
    let leftovers: Vec<_> = fs::read_dir(cargo.join("git"))?.flatten().collect();
    assert_eq!(leftovers.len(), 1);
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

#[test]
fn handoff_zip_index_total_read_budget_is_enforced_before_signature_verification() -> TestResult {
    let f = fixture("handoff-zip-index-budget")?;
    let sealed = sealed_copy(&f)?;
    let mut zip = invalidly_signed_copy(&sealed);
    large_central_directory(&mut zip);
    refused_before_signature(&f, zip, "the zip index is larger than 262144 bytes")
}
