// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::image_candidate::hashing::sha256_hex;

use super::archive::{Archive, REAL, REAL_PLAIN};
use super::harness::{Job, REVISION, Rig};
use super::limits::sparse_blob;
use super::model::Model;

#[test]
fn seal_reports_the_pin_and_the_digest_and_both_feed_push_oci() {
    let rig = Rig::new("seal");
    let sealed = rig.seal(&Job::new(REAL).attested());
    assert!(sealed.result.is_ok(), "{}", sealed.report());
    let sha = sha256_hex(REAL);
    let root = Archive::unpack(REAL).root_digest();
    assert_eq!(
        sealed.output,
        format!("archive-sha256={sha}\ndigest={root}\n")
    );
    assert_eq!(rig.requests(), 0, "seal never opens a connection");

    let pushed = rig.push(&Job::new(REAL).attested().pinned_to(&sha));
    assert!(pushed.result.is_ok(), "{}", pushed.report());
    assert_eq!(pushed.output, format!("digest={root}\n"));

    let plain = rig.seal(&Job::new(REAL_PLAIN));
    assert!(plain.result.is_ok(), "{}", plain.report());
    assert_eq!(
        plain.output,
        format!(
            "archive-sha256={}\ndigest={}\n",
            sha256_hex(REAL_PLAIN),
            Archive::unpack(REAL_PLAIN).root_digest()
        )
    );
}

#[test]
fn seal_refuses_a_mismatch_a_wrong_revision_a_missing_output_and_an_oversize_blob() {
    let rig = Rig::new("seal-refusals");
    let wrong_revision = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let cases = [
        (
            "attestations expected of a plain archive",
            rig.seal(&Job::new(REAL_PLAIN).attested()),
            "OCI archive has no attestation manifests.",
        ),
        (
            "attestations not expected of an attested archive",
            rig.seal(&Job::new(REAL)),
            "OCI archive has attestation manifests but none were expected.",
        ),
        (
            "a revision other than the provenance",
            rig.seal(&Job::new(REAL).attested().revision(wrong_revision)),
            "OCI provenance revision is not the source commit.",
        ),
        (
            "no GITHUB_OUTPUT",
            rig.seal(&Job::new(REAL).attested().without_output()),
            "GITHUB_OUTPUT is not set.",
        ),
    ];
    for (label, outcome, message) in cases {
        assert_eq!(outcome.result, Err(message.to_owned()), "{label}");
        assert_eq!(outcome.output, "", "{label}");
    }
    let control = rig.seal(&Job::new(&Model::real().rebuilt().bytes()).attested());
    assert!(control.result.is_ok(), "{}", control.report());

    let big = rig.path("big.tar");
    sparse_blob(&big, (1 << 30) + 1);
    let oversize = rig.seal_path(&Job::new(&[]).attested(), &big);
    assert_eq!(
        oversize.result,
        Err("OCI archive entry exceeds its size limit.".to_owned())
    );
    assert_eq!(oversize.output, "");
    assert_eq!(rig.requests(), 0);
    std::fs::remove_file(&big).ok();
}

#[test]
fn seal_cli_binary_writes_github_output_and_refuses_bad_revision() {
    let rig = Rig::new("seal-cli");
    let archive = rig.archive_path(REAL);
    let archive_arg = archive.to_string_lossy();
    let output = rig.path("cli-github-output");
    let output_arg = output.to_string_lossy();
    let (ok, stdout, stderr) = rig.binary(
        &[
            "image",
            "seal",
            "--archive",
            archive_arg.as_ref(),
            "--revision",
            REVISION,
            "--attestations",
        ],
        &[("GITHUB_OUTPUT", output_arg.as_ref())],
    );
    assert!(ok, "stdout: {stdout}\nstderr: {stderr}");
    let written = std::fs::read_to_string(&output).unwrap_or_default();
    let expected = format!(
        "archive-sha256={}\ndigest={}\n",
        sha256_hex(REAL),
        Archive::unpack(REAL).root_digest()
    );
    assert_eq!(written, expected);

    std::fs::remove_file(&output).ok();
    let (bad_ok, _, bad_stderr) = rig.binary(
        &[
            "image",
            "seal",
            "--archive",
            archive_arg.as_ref(),
            "--revision",
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "--attestations",
        ],
        &[("GITHUB_OUTPUT", output_arg.as_ref())],
    );
    assert!(!bad_ok);
    assert!(
        bad_stderr.contains("OCI provenance revision is not the source commit."),
        "{bad_stderr}"
    );
    assert!(!output.exists());

    let (malformed_ok, _, malformed_stderr) = rig.binary(
        &[
            "image",
            "seal",
            "--archive",
            archive_arg.as_ref(),
            "--revision",
            "not-a-sha",
            "--attestations",
        ],
        &[("GITHUB_OUTPUT", output_arg.as_ref())],
    );
    assert!(!malformed_ok);
    assert_ne!(malformed_stderr, "");
    assert!(!output.exists());
}
