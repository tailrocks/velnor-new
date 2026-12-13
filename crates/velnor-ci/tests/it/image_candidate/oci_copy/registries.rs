// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::archive::{Archive, INDEX, MANIFEST, REAL};
use super::harness::{HUB, Job, Rig};
use crate::registry_fake::{Fake, Flavor, Flaws, Tamper};

const CDN: &str = "https://production.cloudflare.docker.com/blob";
const EVIL: &str = r#"Bearer realm="https://evil.example/token",service="registry.docker.io""#;

#[derive(Clone, Copy, Debug)]
enum Side {
    Ghcr,
    Hub,
}

struct Flaw {
    label: &'static str,
    side: Side,
    refusal: &'static str,
    make: fn() -> Flaws,
}

fn flaws() -> Vec<Flaw> {
    vec![
        Flaw {
            label: "a foreign realm on a Hub challenge",
            side: Side::Hub,
            refusal: "Registry authentication challenge has an incorrect format.",
            make: || Flaws {
                challenge: Some(EVIL.to_owned()),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a redirect on the Hub manifest and tag reads",
            side: Side::Hub,
            refusal: "Registry manifest redirects are not permitted.",
            make: || Flaws {
                redirect_manifest_get: Some(CDN.to_owned()),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a redirect on the ghcr manifest and tag reads",
            side: Side::Ghcr,
            refusal: "Registry manifest redirects are not permitted.",
            make: || Flaws {
                redirect_manifest_get: Some(CDN.to_owned()),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a tag whose digest header differs from the root",
            side: Side::Ghcr,
            refusal: "Registry tag does not name the pushed digest.",
            make: || Flaws {
                tag_digest_header: Some(format!("sha256:{}", "1".repeat(64))),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a tag whose digest header differs from the root on Hub",
            side: Side::Hub,
            refusal: "Registry tag does not name the pushed digest.",
            make: || Flaws {
                tag_digest_header: Some(format!("sha256:{}", "2".repeat(64))),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a manifest read whose digest header differs from its digest",
            side: Side::Ghcr,
            refusal: "Registry GET digest header is different from the requested digest.",
            make: || Flaws {
                read_digest_header: Some(format!("sha256:{}", "3".repeat(64))),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a manifest served under another content type",
            side: Side::Ghcr,
            refusal: "Registry manifest content type is different from the pushed type.",
            make: || Flaws {
                served_content_type: Some(MANIFEST.to_owned()),
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a manifest read back with other bytes",
            side: Side::Ghcr,
            refusal: "Registry response bytes have an incorrect digest or size.",
            make: || Flaws {
                tamper: Tamper::ManifestBody,
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a Hub blob whose HEAD reports another length",
            side: Side::Hub,
            refusal: "Registry size HEAD verification failed.",
            make: || Flaws {
                tamper: Tamper::BlobHeadLength,
                ..Flaws::default()
            },
        },
        Flaw {
            label: "a ghcr blob whose HEAD reports another length",
            side: Side::Ghcr,
            refusal: "Registry size HEAD verification failed.",
            make: || Flaws {
                tamper: Tamper::BlobHeadLength,
                ..Flaws::default()
            },
        },
    ]
}

fn rig_with(flaw: &Flaw) -> Rig {
    let flawed = (flaw.make)();
    match flaw.side {
        Side::Ghcr => Rig::with("registries", flawed, Flaws::default()),
        Side::Hub => Rig::with("registries", Flaws::default(), flawed),
    }
}

fn requests_to(fake: &Fake, host: &str) -> Vec<String> {
    fake.seen()
        .into_iter()
        .map(|seen| seen.url)
        .filter(|url| url.contains(host))
        .collect()
}

#[test]
fn a_registry_that_misbehaves_fails_the_copy_and_writes_no_output() {
    let control = Rig::new("registries-control");
    let outcome = control.push(&Job::new(REAL).attested().both());
    assert!(outcome.result.is_ok(), "control: {}", outcome.report());
    let root = Archive::unpack(REAL).root_digest();
    assert_eq!(outcome.output, format!("digest={root}\n"));
    assert_eq!(
        control
            .ghcr
            .manifest(&root)
            .map(|(_, media)| media)
            .as_deref(),
        Some(INDEX)
    );

    for flaw in flaws() {
        let rig = rig_with(&flaw);
        let outcome = rig.push(&Job::new(REAL).attested().both());
        assert_eq!(
            outcome.result,
            Err(flaw.refusal.to_owned()),
            "{}",
            flaw.label
        );
        assert_eq!(outcome.output, "", "{}", flaw.label);
        for fake in [&rig.ghcr, &rig.hub] {
            assert!(
                requests_to(fake, "evil.example").is_empty(),
                "{}",
                flaw.label
            );
            for seen in fake.seen() {
                if seen.url.contains(Flavor::Hub.cdn()) || seen.url.contains(Flavor::Ghcr.cdn()) {
                    assert_eq!(seen.authorization, None, "{}: {}", flaw.label, seen.url);
                }
            }
        }
    }
}

#[test]
fn a_ghcr_blob_that_reads_back_with_other_bytes_stops_the_copy_before_any_manifest_or_tag() {
    let corrupt = || Flaws {
        corrupt_blob: true,
        ..Flaws::default()
    };
    let rig = Rig::with("blob-readback", corrupt(), Flaws::default());
    let outcome = rig.push(&Job::new(REAL).attested());
    assert_eq!(
        outcome.result,
        Err("Registry response bytes have an incorrect digest or size.".to_owned())
    );
    assert_eq!(outcome.output, "");
    assert!(rig.ghcr.manifests().is_empty(), "no manifest is written");
    assert!(rig.ghcr.tags().is_empty(), "no tag is written");

    let hub = Rig::with("blob-readback-hub", Flaws::default(), corrupt());
    let accepted = hub.push(&Job::new(REAL).attested().to(&[HUB]));
    assert!(
        accepted.result.is_ok(),
        "Docker Hub blobs are checked by HEAD only: {}",
        accepted.report()
    );
}

#[test]
fn a_second_redirect_on_a_ghcr_blob_read_is_refused_as_a_blob_redirect() {
    let twice = Flaws {
        redirect: Some(
            "https://pkg-containers.githubusercontent.com/ghcr1/blobs/{digest}?se=1".to_owned(),
        ),
        cdn_redirect: Some("https://pkg-containers.githubusercontent.com/elsewhere".to_owned()),
        ..Flaws::default()
    };
    let rig = Rig::with("blob-redirect-twice", twice, Flaws::default());
    let outcome = rig.push(&Job::new(REAL).attested());
    assert_eq!(
        outcome.result,
        Err("Registry blob redirects are not permitted.".to_owned())
    );
    assert_eq!(outcome.output, "");
    assert!(rig.ghcr.manifests().is_empty(), "no manifest is written");
    assert!(rig.ghcr.tags().is_empty(), "no tag is written");
}

#[test]
fn a_ghcr_blob_read_follows_one_redirect_to_the_download_host_without_credentials() {
    let redirected = Flaws {
        redirect: Some(
            "https://pkg-containers.githubusercontent.com/ghcr1/blobs/{digest}?se=1".to_owned(),
        ),
        ..Flaws::default()
    };
    let rig = Rig::with("blob-redirect", redirected, Flaws::default());
    let outcome = rig.push(&Job::new(REAL).attested());
    assert!(outcome.result.is_ok(), "{}", outcome.report());
    let downloads: Vec<_> = rig
        .ghcr
        .seen()
        .into_iter()
        .filter(|seen| {
            seen.url
                .starts_with("https://pkg-containers.githubusercontent.com/")
        })
        .collect();
    assert!(
        !downloads.is_empty(),
        "every blob is read through the redirect"
    );
    for seen in downloads {
        assert_eq!(seen.method, "GET", "{}", seen.url);
        assert_eq!(seen.authorization, None, "{}", seen.url);
    }
}
