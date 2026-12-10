// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_ci::error::CiError;
use velnor_ci::image_candidate::hashing::sha256_hex;
use velnor_ci::io::Response;

use super::{Fake, Seen, Snapshot, State, Stored, Tamper, reply};

fn found(digest: &str, length: usize, content_type: Option<&str>, body: &[u8]) -> Response {
    let mut headers = vec![
        ("docker-content-digest", digest.to_owned()),
        ("content-length", length.to_string()),
    ];
    if let Some(content_type) = content_type {
        headers.push(("content-type", content_type.to_owned()));
    }
    reply(200, &headers, body.to_vec())
}

fn digest_of(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(bytes))
}

fn missing_reference(state: &State, bytes: &[u8]) -> bool {
    let Ok(body) = serde_json::from_slice::<Value>(bytes) else {
        return false;
    };
    let blob_digests = std::iter::once(&body["config"])
        .chain(body["layers"].as_array().into_iter().flatten())
        .filter_map(|descriptor| descriptor["digest"].as_str())
        .filter(|_| body["config"].is_object());
    let child_digests = body["manifests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|descriptor| descriptor["digest"].as_str());
    blob_digests
        .clone()
        .any(|digest| !state.blobs.contains_key(digest))
        || child_digests
            .clone()
            .any(|digest| !state.manifests.contains_key(digest))
}

impl Fake {
    pub(super) fn route(&self, request: &Seen, payload: &[u8]) -> Result<Response, CiError> {
        let flavor = self.flavor;
        let rest = request.url.strip_prefix("https://").unwrap_or_default();
        let (host, tail) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
        if host == flavor.cdn() {
            if request.authorization.is_some() {
                return Ok(reply(403, &[], vec![]));
            }
            if let Some(target) = &self.flaws.cdn_redirect {
                return Ok(reply(307, &[("location", target.clone())], vec![]));
            }
            return Ok(self.download(path));
        }
        match (host, request.method.as_str(), path) {
            (api, "GET", "/v2/") if api == flavor.api() => {
                let challenge = self
                    .flaws
                    .challenge
                    .clone()
                    .unwrap_or_else(|| flavor.challenge());
                return Ok(reply(401, &[("www-authenticate", challenge)], vec![]));
            }
            (token, "GET", "/token") if token == flavor.token_host() => {
                if request.authorization.as_deref() != Some(flavor.basic().as_str()) {
                    return Ok(reply(401, &[], vec![]));
                }
                let body = format!(r#"{{"token":"{}"}}"#, flavor.token());
                return Ok(reply(200, &[], body.into_bytes()));
            }
            (api, _, _) if api == flavor.api() => {}
            _ => return Err(CiError::new(format!("no route to {host}"))),
        }
        if request.authorization.as_deref() != Some(flavor.bearer().as_str()) {
            return Ok(reply(401, &[], vec![]));
        }
        self.object(request, path, query, payload)
    }

    fn object(
        &self,
        request: &Seen,
        path: &str,
        query: &str,
        payload: &[u8],
    ) -> Result<Response, CiError> {
        let repository = path
            .strip_prefix("/v2/")
            .and_then(|rest| rest.split_once('/'))
            .and_then(|(namespace, rest)| Some((namespace, rest.split_once('/')?)));
        let Some((namespace, (name, tail))) = repository else {
            return Ok(reply(404, &[], vec![]));
        };
        let mut state = self.state();
        if request.is_write() {
            let index = state.writes;
            state.writes += 1;
            if self.flaws.fail_write == Some(index) {
                return Ok(reply(500, &[], vec![]));
            }
        }
        match (request.method.as_str(), tail.split_once('/')) {
            ("POST", Some(("blobs", "uploads/"))) => Ok(reply(
                202,
                &[(
                    "location",
                    format!("/v2/{namespace}/{name}/blobs/uploads/u1?_state=abc"),
                )],
                vec![],
            )),
            ("PUT", Some(("blobs", _))) => {
                let digest = query
                    .split('&')
                    .find_map(|pair| pair.strip_prefix("digest="))
                    .unwrap_or_default()
                    .replace("%3A", ":");
                if digest != digest_of(payload) {
                    return Ok(reply(400, &[], vec![]));
                }
                state.blobs.insert(digest, payload.to_vec());
                if self.flaws.drop_blob_put {
                    return Err(CiError::new("connection dropped"));
                }
                Ok(reply(201, &[], vec![]))
            }
            ("PUT", Some(("manifests", reference))) => {
                Ok(Self::put_manifest(&mut state, request, reference, payload))
            }
            (method, Some(("manifests", reference))) => {
                Ok(self.serve_manifest(&state, request, method, reference))
            }
            (method, Some(("blobs", digest))) => Ok(self.serve_blob(&state, method, digest)),
            _ => Ok(reply(404, &[], vec![])),
        }
    }

    fn put_manifest(
        state: &mut State,
        request: &Seen,
        reference: &str,
        payload: &[u8],
    ) -> Response {
        let digest = digest_of(payload);
        let by_digest = reference.starts_with("sha256:");
        let content_type = request.content_type.clone().unwrap_or_default();
        let declared = serde_json::from_slice::<Value>(payload)
            .ok()
            .and_then(|body| body["mediaType"].as_str().map(str::to_owned));
        if (by_digest && reference != digest)
            || declared.is_some_and(|media| media != content_type)
            || missing_reference(state, payload)
        {
            return reply(400, &[], vec![]);
        }
        if !by_digest {
            let snapshot = Snapshot {
                tag: reference.to_owned(),
                blobs: state.blobs.keys().cloned().collect(),
                manifests: state.manifests.keys().cloned().collect(),
            };
            state.at_tag.push(snapshot);
        }
        state.manifests.insert(
            digest.clone(),
            Stored {
                bytes: payload.to_vec(),
                content_type,
            },
        );
        if !by_digest {
            state.tags.insert(reference.to_owned(), digest.clone());
        }
        reply(201, &[("docker-content-digest", digest)], vec![])
    }

    fn serve_manifest(
        &self,
        state: &State,
        request: &Seen,
        method: &str,
        reference: &str,
    ) -> Response {
        let by_tag = !reference.starts_with("sha256:");
        let digest = if by_tag {
            state.tags.get(reference).cloned().unwrap_or_default()
        } else {
            reference.to_owned()
        };
        let Some(stored) = state.manifests.get(&digest) else {
            return reply(404, &[], vec![]);
        };
        let accepted = request
            .accept
            .as_deref()
            .is_none_or(|accept| accept.contains(&stored.content_type));
        if !accepted {
            return reply(404, &[], vec![]);
        }
        if let (Some(target), "GET") = (&self.flaws.redirect_manifest_get, method) {
            return reply(307, &[("location", target.clone())], vec![]);
        }
        let header = match (&self.flaws.tag_digest_header, by_tag) {
            (Some(lie), true) => lie.clone(),
            _ => digest,
        };
        let header = match (&self.flaws.read_digest_header, method) {
            (Some(lie), "GET") => lie.clone(),
            _ => header,
        };
        let content_type = self
            .flaws
            .served_content_type
            .as_deref()
            .unwrap_or(&stored.content_type);
        let mut served = stored.bytes.clone();
        if self.flaws.tamper == Tamper::ManifestBody && method == "GET" {
            served[0] ^= 1;
        }
        let mut response = found(&header, stored.bytes.len(), Some(content_type), &served);
        if method == "HEAD" {
            response.body = Box::new(std::io::Cursor::new(vec![]));
        }
        response
    }

    fn serve_blob(&self, state: &State, method: &str, digest: &str) -> Response {
        let Some(body) = state.blobs.get(digest) else {
            return reply(404, &[], vec![]);
        };
        if method == "HEAD" {
            let length = body.len() + usize::from(self.flaws.tamper == Tamper::BlobHeadLength);
            let mut head = found(digest, length, None, body);
            head.body = Box::new(std::io::Cursor::new(vec![]));
            return head;
        }
        if let Some(target) = &self.flaws.redirect {
            return reply(
                307,
                &[("location", target.replace("{digest}", digest))],
                vec![],
            );
        }
        let mut served = body.clone();
        if self.flaws.corrupt_blob {
            served[0] ^= 1;
        }
        found(digest, body.len(), None, &served)
    }

    fn download(&self, path: &str) -> Response {
        let state = self.state();
        let digest = path.rsplit('/').next().unwrap_or_default();
        state.blobs.get(digest).map_or_else(
            || reply(404, &[], vec![]),
            |body| found(digest, body.len(), None, body),
        )
    }
}
