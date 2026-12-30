// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use velnor_ci::error::CiError;
use velnor_ci::image_deploy::buildkit::choose_buildkit;
use velnor_ci::io::{Request, Response, Transport};

use super::transport::{Fake, Reply};

const MIRROR: &str = "mirror.gcr.io";
const IMAGE: &str =
    "moby/buildkit@sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
const DIGEST: &str = "sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";
const URL: &str = "https://mirror.gcr.io/v2/moby/buildkit/manifests/sha256:baf6138eb8c37644800c7c913fba051e840ebb9ba13eaf92d92ef9a1712d0b4c";

fn headers(digest: Option<&str>) -> Vec<(&'static str, String)> {
    digest.map_or_else(Vec::new, |digest| {
        vec![("docker-content-digest", digest.to_owned())]
    })
}

fn reply(status: u16, digest: Option<&str>) -> Reply {
    Reply {
        status,
        headers: headers(digest),
        body: Vec::new(),
    }
}

struct Unreachable;

impl Transport for Unreachable {
    fn send(&self, _request: Request<'_>) -> Result<Response, CiError> {
        Err(CiError::new("connection refused"))
    }
}

#[test]
fn a_mirror_that_serves_the_digest_is_chosen() {
    let fake = Fake::default().with("GET", URL, reply(200, Some(DIGEST)));
    let chosen =
        choose_buildkit(&fake, MIRROR, IMAGE).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(chosen, format!("{MIRROR}/{IMAGE}"));
    let seen = fake.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "GET");
    assert_eq!(seen[0].url, URL);
    assert!(seen[0].authorization.is_none());
    let accept = seen[0].accept.as_deref().unwrap_or_default();
    assert!(
        accept.contains("application/vnd.oci.image.index.v1+json"),
        "{accept}"
    );
    assert!(
        accept.contains("application/vnd.docker.distribution.manifest.list.v2+json"),
        "{accept}"
    );
}

#[test]
fn an_unavailable_or_wrong_mirror_reply_falls_back_to_the_canonical_image() {
    for reply in [
        reply(404, None),
        reply(500, None),
        reply(
            200,
            Some("sha256:0000000000000000000000000000000000000000000000000000000000000000"),
        ),
        reply(200, None),
    ] {
        let fake = Fake::default().with("GET", URL, reply);
        let chosen =
            choose_buildkit(&fake, MIRROR, IMAGE).unwrap_or_else(|error| unreachable!("{error}"));
        assert_eq!(chosen, IMAGE);
        assert_eq!(fake.seen().len(), 1);
    }
    let chosen = choose_buildkit(&Unreachable, MIRROR, IMAGE)
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(chosen, IMAGE);
}

#[test]
fn a_mirror_or_image_that_is_not_valid_is_refused_without_a_request() {
    let fake = Fake::default();
    for mirror in [
        "",
        "https://mirror.gcr.io",
        "mirror.gcr.io/v2",
        "MIRROR.gcr.io",
        "mirror..gcr.io",
        ".mirror.gcr.io",
        "mirror.gcr.io:",
        "mirror.gcr.io:0",
        "mirror.gcr.io:65536",
        "mirror gcr.io",
    ] {
        assert!(choose_buildkit(&fake, mirror, IMAGE).is_err(), "{mirror}");
    }
    let upper = "A".repeat(64);
    let short = "a".repeat(63);
    for image in [
        "moby/buildkit".to_owned(),
        format!("moby/buildkit@sha256:{short}"),
        format!("moby/buildkit@sha256:{upper}"),
        format!("moby/buildkit@md5:{}", "a".repeat(64)),
        format!("moby/buildkit/extra@sha256:{}", "a".repeat(64)),
        format!("../x@sha256:{}", "a".repeat(64)),
        format!("moby//buildkit@sha256:{}", "a".repeat(64)),
        format!("Moby/buildkit@sha256:{}", "a".repeat(64)),
    ] {
        assert!(choose_buildkit(&fake, MIRROR, &image).is_err(), "{image}");
    }
    assert!(fake.seen().is_empty());
}

fn binary(mirror: &str, image: &str, outputs: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["image", "buildkit", "--mirror", mirror, "--image", image])
        .env("GITHUB_OUTPUT", outputs)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}

#[test]
fn the_command_writes_the_fallback_image_to_github_output() {
    let repo = crate::io::Repo::empty("buildkit");
    let outputs = repo.root().join("buildkit-output");
    fs::write(&outputs, "").unwrap_or_else(|error| unreachable!("{error}"));
    let output = binary("127.0.0.1:1", IMAGE, &outputs);
    assert!(output.status.success(), "{output:?}");
    let written = fs::read_to_string(&outputs).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(written, format!("image={IMAGE}\n"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(IMAGE), "{stdout}");
}

#[test]
fn the_command_refuses_invalid_input_without_writing_output() {
    let repo = crate::io::Repo::empty("buildkit");
    let outputs = repo.root().join("buildkit-output-invalid");
    fs::write(&outputs, "").unwrap_or_else(|error| unreachable!("{error}"));
    let output = binary("https://mirror.gcr.io", IMAGE, &outputs);
    assert!(!output.status.success(), "{output:?}");
    let written = fs::read_to_string(&outputs).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(written, "");
}
