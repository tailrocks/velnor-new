// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::io;

use zeroize::Zeroizing;

use super::transport::{Body, Request, Response, Transport};
use crate::error::CiError;
use crate::image_candidate::hashing::{Hashing, is_limit};
use crate::image_publish::challenge;
use crate::image_publish::digest::Digest;
use crate::image_publish::location::{self, DOWNLOAD_HOST, Kind};
use crate::image_publish::media::Manifest;
use crate::image_publish::target::{Host, Target};

pub(super) const MAX_BODY: u64 = 2 * 1024 * 1024;
pub(super) const MANIFEST_ACCEPT: &str =
    "application/vnd.oci.image.manifest.v1+json, application/vnd.oci.image.index.v1+json";
const BLOB_TYPE: &str = "application/octet-stream";

pub(super) fn fail<T>(message: &str) -> Result<T, CiError> {
    Err(CiError::new(message))
}

pub struct Credential {
    pub username: String,
    pub secret: Zeroizing<String>,
}

impl fmt::Debug for Credential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Credential").finish_non_exhaustive()
    }
}

pub struct Registry<'a> {
    transport: &'a dyn Transport,
    pub(super) target: Target,
    token: Zeroizing<String>,
}

impl fmt::Debug for Registry<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Registry").finish_non_exhaustive()
    }
}

impl<'a> Registry<'a> {
    pub fn login(
        transport: &'a dyn Transport,
        target: &Target,
        credential: &Credential,
    ) -> Result<Self, CiError> {
        let host = target.host;
        let challenged = send(
            transport,
            host.registry(),
            "GET",
            location::api(host),
            Vec::new(),
            Body::Empty,
        )?;
        let header = challenged.header("www-authenticate").map(str::to_owned);
        if challenged.status != 401 {
            return fail("Registry did not ask for authentication.");
        }
        challenge::verify(host, header.as_deref().unwrap_or_default())?;
        let basic = challenge::basic(&credential.username, &credential.secret);
        let exchanged = send(
            transport,
            host.token_host(),
            "GET",
            challenge::token_url(target),
            vec![
                ("Authorization", basic.as_str().to_owned()),
                ("Accept", "application/json".to_owned()),
            ],
            Body::Empty,
        )?;
        if exchanged.status != 200 {
            return fail("Registry token request failed.");
        }
        let token = challenge::token(&exchanged.bounded(MAX_BODY)?)?;
        Ok(Self {
            transport,
            target: target.clone(),
            token,
        })
    }

    fn signed(
        &self,
        method: &'static str,
        url: String,
        mut headers: Vec<(&'static str, String)>,
        body: Body<'_>,
    ) -> Result<Response, CiError> {
        headers.insert(
            0,
            ("Authorization", format!("Bearer {}", self.token.as_str())),
        );
        send(
            self.transport,
            self.target.host.registry(),
            method,
            url,
            headers,
            body,
        )
    }

    pub(super) fn request(
        &self,
        method: &'static str,
        url: String,
        headers: Vec<(&'static str, String)>,
        body: Body<'_>,
    ) -> Result<Response, CiError> {
        let response = self.signed(method, url, headers, body)?;
        if (300..400).contains(&response.status) {
            return fail("Registry redirects are not accepted.");
        }
        Ok(response)
    }

    pub fn exists(&self, kind: Kind, digest: &Digest, size: u64) -> Result<bool, CiError> {
        let headers = match kind {
            Kind::Manifests => vec![("Accept", MANIFEST_ACCEPT.to_owned())],
            Kind::Blobs => Vec::new(),
        };
        let url = location::object(&self.target, kind, digest);
        let response = self.request("HEAD", url, headers, Body::Empty)?;
        if response.status == 404 {
            return Ok(false);
        }
        if response.status != 200
            || response.header("docker-content-digest") != Some(digest.as_str())
        {
            return fail("Registry digest HEAD verification failed.");
        }
        if response.header("content-length") != Some(size.to_string().as_str()) {
            return fail("Registry size HEAD verification failed.");
        }
        Ok(true)
    }

    pub fn verify(&self, kind: Kind, digest: &Digest, size: u64) -> Result<(), CiError> {
        let url = location::object(&self.target, kind, digest);
        match kind {
            Kind::Blobs if self.target.host == Host::DockerHub => {
                if self.exists(kind, digest, size)? {
                    Ok(())
                } else {
                    fail("Registry blob is absent.")
                }
            }
            Kind::Blobs => self.read(url, digest, size, BLOB_TYPE, None),
            Kind::Manifests => self.read(url, digest, size, MANIFEST_ACCEPT, None),
        }
    }

    pub(super) fn read(
        &self,
        url: String,
        digest: &Digest,
        size: u64,
        accept: &str,
        media: Option<Manifest>,
    ) -> Result<(), CiError> {
        let blob = accept == BLOB_TYPE;
        let mut response =
            self.signed("GET", url, vec![("Accept", accept.to_owned())], Body::Empty)?;
        if blob && matches!(response.status, 302 | 307) {
            response = self.download(&response, digest)?;
        }
        if (300..400).contains(&response.status) {
            return fail(if blob {
                "Registry blob redirects are not permitted."
            } else {
                "Registry manifest redirects are not permitted."
            });
        }
        if response.status != 200 {
            return fail("Registry GET status is incorrect.");
        }
        if response.header("content-length") != Some(size.to_string().as_str()) {
            return fail("Registry GET size is different from the specified size.");
        }
        if response
            .header("docker-content-digest")
            .is_some_and(|header| header != digest.as_str())
        {
            return fail("Registry GET digest header is different from the requested digest.");
        }
        if let Some(media) = media {
            let served = response
                .header("content-type")
                .and_then(|value| value.split(';').next())
                .map(str::trim);
            if served != Some(media.media_type()) {
                return fail("Registry manifest content type is different from the pushed type.");
            }
        }
        let mut hashing = Hashing::new(response.body, size);
        let copied = io::copy(&mut hashing, &mut io::sink());
        if copied.is_err_and(|error| !is_limit(&error)) {
            return fail("Registry GET request failed or timed out.");
        }
        let (sha, received) = hashing.finish();
        if received != size || sha != digest.hex() {
            return fail("Registry response bytes have an incorrect digest or size.");
        }
        Ok(())
    }

    fn download(&self, redirect: &Response, digest: &Digest) -> Result<Response, CiError> {
        let target = redirect.header("location").unwrap_or_default();
        let url = location::download(target, digest)?;
        send(
            self.transport,
            DOWNLOAD_HOST,
            "GET",
            url,
            vec![("Accept", BLOB_TYPE.to_owned())],
            Body::Empty,
        )
    }
}

fn send(
    transport: &dyn Transport,
    host: &str,
    method: &'static str,
    url: String,
    headers: Vec<(&'static str, String)>,
    body: Body<'_>,
) -> Result<Response, CiError> {
    location::fixed(&url, host)?;
    transport.send(Request {
        method,
        url,
        headers,
        body,
    })
}
