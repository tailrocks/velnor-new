// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use velnor_ci::error::CiError;
use velnor_ci::image_candidate::hashing::sha256_hex;
use velnor_ci::io::{Body, Request, Response, Transport};

mod routes;

pub(crate) const TOKEN: &str = "secret-token-value-0123456789";
pub(crate) const ACTOR: &str = "octocat";
pub(crate) const REGISTRY_TOKEN: &str = "registry-token-0123456789";
pub(crate) const HUB_USER: &str = "hubuser";
pub(crate) const HUB_SECRET: &str = "hub-secret-value-0123456789";
pub(crate) const HUB_REGISTRY_TOKEN: &str = "hub-registry-token-0123456789";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flavor {
    Ghcr,
    Hub,
}

impl Flavor {
    pub(crate) const fn api(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::Hub => "registry-1.docker.io",
        }
    }

    pub(crate) const fn token_host(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::Hub => "auth.docker.io",
        }
    }

    pub(crate) const fn service(self) -> &'static str {
        match self {
            Self::Ghcr => "ghcr.io",
            Self::Hub => "registry.docker.io",
        }
    }

    pub(crate) const fn cdn(self) -> &'static str {
        match self {
            Self::Ghcr => "pkg-containers.githubusercontent.com",
            Self::Hub => "production.cloudflare.docker.com",
        }
    }

    pub(crate) fn basic(self) -> String {
        let (user, secret) = match self {
            Self::Ghcr => (ACTOR, TOKEN),
            Self::Hub => (HUB_USER, HUB_SECRET),
        };
        format!("Basic {}", STANDARD.encode(format!("{user}:{secret}")))
    }

    pub(crate) fn bearer(self) -> String {
        match self {
            Self::Ghcr => format!("Bearer {REGISTRY_TOKEN}"),
            Self::Hub => format!("Bearer {HUB_REGISTRY_TOKEN}"),
        }
    }

    fn token(self) -> &'static str {
        match self {
            Self::Ghcr => REGISTRY_TOKEN,
            Self::Hub => HUB_REGISTRY_TOKEN,
        }
    }

    fn challenge(self) -> String {
        format!(
            r#"Bearer realm="https://{}/token",service="{}""#,
            self.token_host(),
            self.service()
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) authorization: Option<String>,
    pub(crate) content_type: Option<String>,
    pub(crate) accept: Option<String>,
}

impl Seen {
    pub(crate) fn is_write(&self) -> bool {
        matches!(self.method.as_str(), "POST" | "PUT")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tamper {
    #[default]
    Nothing,
    ManifestBody,
    BlobHeadLength,
}

#[derive(Default)]
pub(crate) struct Flaws {
    pub(crate) corrupt_blob: bool,
    pub(crate) redirect: Option<String>,
    pub(crate) cdn_redirect: Option<String>,
    pub(crate) drop_blob_put: bool,
    pub(crate) challenge: Option<String>,
    pub(crate) fail_write: Option<usize>,
    pub(crate) redirect_manifest_get: Option<String>,
    pub(crate) tag_digest_header: Option<String>,
    pub(crate) read_digest_header: Option<String>,
    pub(crate) served_content_type: Option<String>,
    pub(crate) tamper: Tamper,
}

pub(super) struct Stored {
    pub(super) bytes: Vec<u8>,
    pub(super) content_type: String,
}

#[derive(Clone, Debug)]
pub(crate) struct Snapshot {
    pub(crate) tag: String,
    pub(crate) blobs: Vec<String>,
    pub(crate) manifests: Vec<String>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) blobs: BTreeMap<String, Vec<u8>>,
    pub(super) manifests: BTreeMap<String, Stored>,
    pub(super) tags: BTreeMap<String, String>,
    pub(super) log: Vec<Seen>,
    pub(super) at_tag: Vec<Snapshot>,
    pub(super) writes: usize,
}

pub(crate) struct Fake {
    pub(super) flavor: Flavor,
    pub(super) state: Mutex<State>,
    pub(super) flaws: Flaws,
}

impl Default for Fake {
    fn default() -> Self {
        Self::with(Flaws::default())
    }
}

pub(super) fn reply(status: u16, headers: &[(&str, String)], body: Vec<u8>) -> Response {
    Response {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
        body: Box::new(Cursor::new(body)),
    }
}

impl Fake {
    pub(crate) fn with(flaws: Flaws) -> Self {
        Self::of(Flavor::Ghcr, flaws)
    }

    pub(crate) fn hub(flaws: Flaws) -> Self {
        Self::of(Flavor::Hub, flaws)
    }

    fn of(flavor: Flavor, flaws: Flaws) -> Self {
        Self {
            flavor,
            state: Mutex::default(),
            flaws,
        }
    }

    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn seen(&self) -> Vec<Seen> {
        self.state().log.clone()
    }

    pub(crate) fn writes(&self) -> Vec<Seen> {
        self.seen().into_iter().filter(Seen::is_write).collect()
    }

    pub(crate) fn holds(&self, other: &Self) {
        let theirs = other.state();
        let mut mine = self.state();
        mine.blobs.extend(theirs.blobs.clone());
        for (digest, stored) in &theirs.manifests {
            mine.manifests.insert(
                digest.clone(),
                Stored {
                    bytes: stored.bytes.clone(),
                    content_type: stored.content_type.clone(),
                },
            );
        }
    }

    pub(crate) fn tag_snapshots(&self) -> Vec<Snapshot> {
        self.state().at_tag.clone()
    }

    pub(crate) fn blobs(&self) -> Vec<String> {
        self.state().blobs.keys().cloned().collect()
    }

    pub(crate) fn manifests(&self) -> Vec<String> {
        self.state().manifests.keys().cloned().collect()
    }

    pub(crate) fn tags(&self) -> BTreeMap<String, String> {
        self.state().tags.clone()
    }

    pub(crate) fn blob(&self, digest: &str) -> Option<Vec<u8>> {
        self.state().blobs.get(digest).cloned()
    }

    pub(crate) fn manifest(&self, digest: &str) -> Option<(Vec<u8>, String)> {
        let state = self.state();
        let stored = state.manifests.get(digest)?;
        Some((stored.bytes.clone(), stored.content_type.clone()))
    }

    pub(crate) fn seed_blob(&self, bytes: &[u8]) {
        let digest = format!("sha256:{}", sha256_hex(bytes));
        self.state().blobs.insert(digest, bytes.to_vec());
    }

    pub(crate) fn seed_tag(&self, tag: &str, bytes: &[u8], content_type: &str) {
        let digest = format!("sha256:{}", sha256_hex(bytes));
        let mut state = self.state();
        state.manifests.insert(
            digest.clone(),
            Stored {
                bytes: bytes.to_vec(),
                content_type: content_type.to_owned(),
            },
        );
        state.tags.insert(tag.to_owned(), digest);
    }
}

impl Transport for Fake {
    fn send(&self, request: Request<'_>) -> Result<Response, CiError> {
        let Request {
            method,
            url,
            headers,
            body,
        } = request;
        let mut declared_length = true;
        let payload = match body {
            Body::Empty => Vec::new(),
            Body::Bytes(bytes) => bytes.to_vec(),
            Body::Stream { mut reader, length } => {
                let mut data = Vec::new();
                reader
                    .read_to_end(&mut data)
                    .map_err(|e| CiError::new(e.to_string()))?;
                declared_length = data.len() as u64 == length;
                data
            }
        };
        let header = |name: &str| {
            headers
                .iter()
                .find(|(known, _)| known.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        };
        let seen = Seen {
            method: method.to_owned(),
            authorization: header("authorization"),
            content_type: header("content-type"),
            accept: header("accept"),
            url,
        };
        self.state().log.push(seen.clone());
        if !declared_length {
            return Ok(reply(400, &[], vec![]));
        }
        self.route(&seen, &payload)
    }
}
