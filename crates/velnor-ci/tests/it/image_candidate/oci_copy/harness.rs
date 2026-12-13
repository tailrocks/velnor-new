// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use velnor_ci::cli::{ImagePushOciArgs, ImageSealArgs};
use velnor_ci::error::CiError;
use velnor_ci::image_candidate::hashing::sha256_hex;
use velnor_ci::image_publish::pins::{ArchiveSha256, Revision};
use velnor_ci::image_publish::target::{Tag, Target};
use velnor_ci::io::{CopyRun, Credential, Request, Response, Transport, push_oci_with, seal_with};
use zeroize::Zeroizing;

use crate::registry_fake::{ACTOR, Fake, Flaws, HUB_SECRET, HUB_USER, TOKEN};
use crate::support::fresh_dir;

pub(crate) const REVISION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(crate) const TAG: &str = "sha-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(crate) const GHCR: &str = "ghcr.io/tailrocks/app";
pub(crate) const HUB: &str = "docker.io/tailrocks/app";

struct Split<'a> {
    ghcr: &'a Fake,
    hub: &'a Fake,
}

impl Transport for Split<'_> {
    fn send(&self, request: Request<'_>) -> Result<Response, CiError> {
        let host = request.url.strip_prefix("https://").unwrap_or_default();
        let host = &host[..host.find(['/', '?']).unwrap_or(host.len())];
        let hub = [
            "registry-1.docker.io",
            "auth.docker.io",
            "production.cloudflare.docker.com",
        ];
        if hub.contains(&host) {
            self.hub.send(request)
        } else {
            self.ghcr.send(request)
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Credentials {
    Both,
    GhcrOnly,
    HubOnly,
    Neither,
}

pub(crate) struct Job<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) attestations: bool,
    pub(crate) images: Vec<&'a str>,
    pub(crate) sha: Option<String>,
    pub(crate) revision: &'a str,
    pub(crate) tag: Option<&'a str>,
    pub(crate) credentials: Credentials,
    pub(crate) output: bool,
}

impl<'a> Job<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            attestations: false,
            images: vec![GHCR],
            sha: None,
            revision: REVISION,
            tag: None,
            credentials: Credentials::Both,
            output: true,
        }
    }

    pub(crate) fn attested(mut self) -> Self {
        self.attestations = true;
        self
    }

    pub(crate) fn to(mut self, images: &[&'a str]) -> Self {
        self.images = images.to_vec();
        self
    }

    pub(crate) fn both(self) -> Self {
        self.to(&[GHCR, HUB])
    }

    pub(crate) fn pinned_to(mut self, sha: &str) -> Self {
        self.sha = Some(sha.to_owned());
        self
    }

    pub(crate) fn revision(mut self, revision: &'a str) -> Self {
        self.revision = revision;
        self
    }

    pub(crate) fn tagged(mut self, tag: &'a str) -> Self {
        self.tag = Some(tag);
        self
    }

    pub(crate) fn without_credentials(mut self) -> Self {
        self.credentials = Credentials::Neither;
        self
    }

    pub(crate) fn with_credentials_for(mut self, image: &str) -> Self {
        self.credentials = if image == GHCR {
            Credentials::GhcrOnly
        } else {
            Credentials::HubOnly
        };
        self
    }

    pub(crate) fn without_output(mut self) -> Self {
        self.output = false;
        self
    }
}

pub(crate) struct Outcome {
    pub(crate) result: Result<String, String>,
    pub(crate) output: String,
}

impl Outcome {
    pub(crate) fn report(&self) -> &str {
        self.result.as_deref().unwrap_or_else(|e| e)
    }
}

pub(crate) struct Rig {
    dir: velnor_test_support::ScratchDir,
    pub(crate) ghcr: Fake,
    pub(crate) hub: Fake,
}

fn credential(user: &str, secret: &str) -> Credential {
    Credential {
        username: user.to_owned(),
        secret: Zeroizing::new(secret.to_owned()),
    }
}

impl Rig {
    pub(crate) fn new(label: &str) -> Self {
        Self::with(label, Flaws::default(), Flaws::default())
    }

    pub(crate) fn with(label: &str, ghcr: Flaws, hub: Flaws) -> Self {
        Self {
            dir: fresh_dir("velnor-ci-oci-copy", label),
            ghcr: Fake::with(ghcr),
            hub: Fake::hub(hub),
        }
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    pub(crate) fn requests(&self) -> usize {
        self.ghcr.seen().len() + self.hub.seen().len()
    }

    pub(crate) fn writes(&self) -> usize {
        self.ghcr.writes().len() + self.hub.writes().len()
    }

    pub(crate) fn archive_path(&self, bytes: &[u8]) -> PathBuf {
        let path = self.path("archive.tar");
        fs::remove_file(&path).ok();
        fs::write(&path, bytes).unwrap_or_else(|e| unreachable!("{e}"));
        path
    }

    pub(crate) fn push(&self, job: &Job<'_>) -> Outcome {
        let archive = self.archive_path(job.bytes);
        self.push_path(job, &archive)
    }

    pub(crate) fn push_path(&self, job: &Job<'_>, archive: &Path) -> Outcome {
        let output = self.path("output");
        fs::remove_file(&output).ok();
        let sha = job.sha.clone().unwrap_or_else(|| sha256_hex(job.bytes));
        let args = ImagePushOciArgs {
            archive: archive.to_path_buf(),
            archive_sha256: ArchiveSha256::parse(&sha).unwrap_or_else(|e| unreachable!("{e}")),
            revision: Revision::parse(job.revision).unwrap_or_else(|e| unreachable!("{e}")),
            tag: Tag::parse(
                &job.tag
                    .map_or_else(|| format!("sha-{}", job.revision), str::to_owned),
            )
            .unwrap_or_else(|e| unreachable!("{e}")),
            image: job
                .images
                .iter()
                .map(|image| Target::parse(image).unwrap_or_else(|e| unreachable!("{e}")))
                .collect(),
            attestations: job.attestations,
        };
        let split = Split {
            ghcr: &self.ghcr,
            hub: &self.hub,
        };
        let run = CopyRun {
            output: job.output.then(|| output.clone()),
            ghcr: matches!(job.credentials, Credentials::Both | Credentials::GhcrOnly)
                .then(|| credential(ACTOR, TOKEN)),
            hub: matches!(job.credentials, Credentials::Both | Credentials::HubOnly)
                .then(|| credential(HUB_USER, HUB_SECRET)),
            transport: &split,
        };
        let result = push_oci_with(&args, &run).map_err(|e| e.to_string());
        Outcome {
            result,
            output: fs::read_to_string(&output).unwrap_or_default(),
        }
    }

    pub(crate) fn seal(&self, job: &Job<'_>) -> Outcome {
        let archive = self.archive_path(job.bytes);
        self.seal_path(job, &archive)
    }

    pub(crate) fn seal_path(&self, job: &Job<'_>, archive: &Path) -> Outcome {
        let output = self.path("seal-output");
        fs::remove_file(&output).ok();
        let args = ImageSealArgs {
            archive: archive.to_path_buf(),
            revision: Revision::parse(job.revision).unwrap_or_else(|e| unreachable!("{e}")),
            attestations: job.attestations,
        };
        let result =
            seal_with(&args, job.output.then_some(output.as_path())).map_err(|e| e.to_string());
        Outcome {
            result,
            output: fs::read_to_string(&output).unwrap_or_default(),
        }
    }

    pub(crate) fn binary(&self, args: &[&str], envs: &[(&str, &str)]) -> (bool, String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
            .env_clear()
            .args(args)
            .envs(envs.iter().copied())
            .current_dir(self.path("."))
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }
}
