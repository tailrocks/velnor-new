// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use velnor_ci::image_candidate::hashing::sha256_hex;

use super::archive::{Archive, Model, REAL};
use super::harness::{GHCR, HUB, Job, REVISION, Rig, TAG};
use crate::registry_fake::{ACTOR, TOKEN};

const NOT_PINNED: &str = "OCI archive is not the sealed archive.";

#[test]
fn an_archive_that_is_not_the_pinned_one_causes_no_request() {
    let pinned = sha256_hex(REAL);
    let rig = Rig::new("pinned");
    let outcome = rig.push(&Job::new(REAL).attested().pinned_to(&pinned));
    assert!(outcome.result.is_ok(), "control: {}", outcome.report());

    let mut other = Model::real();
    other.layers.push(b"another layer".to_vec());
    other.runtime["layers"] = serde_json::json!([
        other.runtime["layers"][0].clone(),
        other.runtime["layers"][0].clone()
    ]);
    let other = other.rebuilt().bytes();
    let own = Rig::new("other-valid");
    assert!(
        own.push(&Job::new(&other).attested()).result.is_ok(),
        "the substitute is a valid image"
    );

    let mut flipped = Archive::unpack(REAL);
    let built = Model::real().build();
    let name = Archive::blob_name(&built.layers[0]);
    let mut data = built.archive.get(&name);
    data[0] ^= 1;
    flipped.set(&name, &data);
    for (label, bytes) in [
        ("a valid substitute", other),
        (
            "a byte flipped after sealing",
            built_with(&flipped, &built.archive, &name, &data),
        ),
    ] {
        let rig = Rig::new("substitute");
        let outcome = rig.push(&Job::new(&bytes).attested().pinned_to(&pinned));
        assert_eq!(outcome.result, Err(NOT_PINNED.to_owned()), "{label}");
        assert_eq!(rig.requests(), 0, "{label}");
        assert_eq!(outcome.output, "", "{label}");
    }
}

fn built_with(_unused: &Archive, base: &Archive, name: &str, data: &[u8]) -> Vec<u8> {
    let mut archive = base.clone();
    archive.set(name, data);
    archive.bytes()
}

#[test]
fn a_missing_credential_output_variable_or_symlinked_archive_causes_no_request() {
    let bytes = Model::real().rebuilt().bytes();
    let control = Rig::new("inputs-control");
    assert!(
        control
            .push(&Job::new(&bytes).attested().both())
            .result
            .is_ok()
    );

    let rig = Rig::new("no-credentials");
    for image in [GHCR, HUB] {
        let outcome = rig.push(
            &Job::new(&bytes)
                .attested()
                .to(&[image])
                .without_credentials(),
        );
        let host = if image == GHCR {
            "ghcr.io"
        } else {
            "docker.io"
        };
        assert_eq!(
            outcome.result,
            Err(format!("Credentials for {host} are missing."))
        );
    }
    let rig2 = Rig::new("no-output");
    let outcome = rig2.push(&Job::new(&bytes).attested().without_output());
    assert_eq!(outcome.result, Err("GITHUB_OUTPUT is not set.".to_owned()));

    let rig3 = Rig::new("symlink");
    let target = rig3.archive_path(&bytes);
    let link = rig3.path("link.tar");
    symlink(&target, &link).unwrap_or_else(|e| unreachable!("{e}"));
    let outcome = rig3.push_path(&Job::new(&bytes).attested(), &link);
    assert_eq!(
        outcome.result,
        Err("OCI archive must be a regular file.".to_owned())
    );
    for rig in [&rig, &rig2, &rig3] {
        assert_eq!(rig.requests(), 0);
    }
}

#[test]
fn the_command_line_refuses_malformed_inputs_before_any_request_and_leaks_nothing() {
    let rig = Rig::new("cli");
    let archive = rig.archive_path(REAL);
    let archive = archive.to_string_lossy().into_owned();
    let sha = sha256_hex(REAL);
    let run = |overrides: &[(&str, &str)]| {
        let mut args = vec![
            ("--archive", archive.as_str()),
            ("--archive-sha256", sha.as_str()),
            ("--revision", REVISION),
            ("--tag", TAG),
            ("--image", GHCR),
        ];
        for (flag, value) in overrides {
            for pair in &mut args {
                if pair.0 == *flag {
                    pair.1 = value;
                }
            }
        }
        let args: Vec<&str> = ["image", "push-oci"]
            .into_iter()
            .chain(args.iter().flat_map(|(f, v)| [*f, *v]))
            .collect();
        rig.binary(&args, &[("GITHUB_TOKEN", TOKEN), ("GITHUB_ACTOR", ACTOR)])
    };
    let cases: [(&str, &str, &str); 7] = [
        (
            "--archive-sha256",
            "",
            "Archive sha256 must be 64 lowercase hexadecimal characters.",
        ),
        (
            "--archive-sha256",
            "abc",
            "Archive sha256 must be 64 lowercase hexadecimal characters.",
        ),
        (
            "--archive-sha256",
            &sha.to_uppercase(),
            "Archive sha256 must be 64 lowercase hexadecimal characters.",
        ),
        (
            "--revision",
            "abc",
            "Revision must be 40 lowercase hexadecimal characters.",
        ),
        (
            "--revision",
            &REVISION.to_uppercase(),
            "Revision must be 40 lowercase hexadecimal characters.",
        ),
        (
            "--tag",
            "a/b",
            "Tag must be 1 to 128 letters, digits, '.', '_' or '-', and must not start with '.' or '-'.",
        ),
        (
            "--image",
            "evil.example/a/b",
            "Image must be ghcr.io/<namespace>/<name>, docker.io/<namespace>/<name> or index.docker.io/<namespace>/<name>.",
        ),
    ];
    for (flag, value, message) in cases {
        let (ok, stdout, stderr) = run(&[(flag, value)]);
        assert!(!ok, "{flag} {value}");
        assert!(stderr.contains(message), "{flag} {value}: {stderr}");
        assert_eq!(stdout, "");
        assert!(!stderr.contains(TOKEN));
    }
    let (ok, _, stderr) = run(&[("--archive", "missing.tar")]);
    assert!(!ok);
    assert!(
        stderr.contains("OCI archive must be a regular file."),
        "the control passes parsing: {stderr}"
    );
    let _ = Archive::default();
}
