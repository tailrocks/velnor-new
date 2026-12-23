// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Output;
use std::time::{Duration, Instant};

use super::fixture;
use super::world::{SIGNING_SEED, TestResult, recipients, run, stderr, write};

const UPLOAD_BYTES: usize = 24 << 20;
const DIVISOR: &str = "20";

fn seal_with_stalls(
    name: &str,
    stalls: usize,
) -> Result<(Output, usize, bool), Box<dyn std::error::Error>> {
    let f = fixture(name)?;
    let mut noise = 1_u64;
    let pack: Vec<u8> = (0..UPLOAD_BYTES)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 7;
            noise ^= noise << 17;
            noise.to_le_bytes()[0]
        })
        .collect();
    write(
        &f.sealer
            .dir
            .join("temp/velnor-sources/test-a/git/db/dep-1/objects/pack/more.pack"),
        &pack,
    )?;
    f.world.server.stall_uploads(stalls);
    let mut command = f.world.base(&f.sealer);
    command
        .env("VELNOR_CI_TIMEOUT_DIVISOR", DIVISOR)
        .env("VELNOR_SOURCES_SIGNING_KEY", SIGNING_SEED)
        .env(
            "VELNOR_SOURCES_RECIPIENTS",
            recipients(&[("test-a", "test-a", 30, &[0])]),
        )
        .args(["sources", "seal", "--into"])
        .arg(f.sealer.dir.join("out"))
        .args(["--recipients-env", "VELNOR_SOURCES_RECIPIENTS"])
        .args(["--asset", &f.asset]);
    let output = run(&mut command)?;
    Ok((
        output,
        f.world.server.count("upload"),
        f.world.server.has_artifact("velnor-sources-test-a-1"),
    ))
}

#[test]
fn handoff_an_upload_that_makes_no_progress_is_dropped_and_tried_again() -> TestResult {
    let (output, uploads, arrived) = seal_with_stalls("handoff-upload-stall", 1)?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(uploads, 2);
    assert!(arrived);
    assert!(
        stderr(&output).contains("trying again"),
        "{}",
        stderr(&output)
    );
    Ok(())
}

#[test]
fn handoff_an_upload_that_never_makes_progress_fails_long_before_the_transfer_limit() -> TestResult
{
    let started = Instant::now();
    let (output, uploads, arrived) = seal_with_stalls("handoff-upload-dead", usize::MAX)?;
    assert!(!output.status.success());
    assert_eq!(uploads, 3);
    assert!(!arrived);
    assert!(
        stderr(&output).contains("the blob upload failed after 3 attempts"),
        "{}",
        stderr(&output)
    );
    assert!(started.elapsed() < Duration::from_secs(60));
    Ok(())
}
