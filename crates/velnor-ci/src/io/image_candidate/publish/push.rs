// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, Read};

use super::registry::{MANIFEST_ACCEPT, Registry, fail};
use super::transport::Body;
use crate::error::CiError;
use crate::image_candidate::hashing::sha256_hex;
use crate::image_publish::digest::Digest;
use crate::image_publish::location::{self, Kind};
use crate::image_publish::media::Manifest;

pub type OpenBlob<'s> = dyn Fn() -> io::Result<Box<dyn Read + Send + 's>> + Sync + 's;

impl Registry<'_> {
    pub fn push_blob(
        &self,
        digest: &Digest,
        size: u64,
        open: &OpenBlob<'_>,
    ) -> Result<(), CiError> {
        if self.exists(Kind::Blobs, digest, size)? {
            return Ok(());
        }
        let uploads = location::uploads(&self.target);
        let started = self.request("POST", uploads, Vec::new(), Body::Bytes(&[]))?;
        let target = started.header("location").map(str::to_owned);
        let Some(target) = target.filter(|_| started.status == 202) else {
            return fail("Registry upload session could not start.");
        };
        let url = location::with_digest(&location::upload(&self.target, &target)?, digest)?;
        let reader = open().map_err(|_| CiError::new("Cannot read OCI blob from archive."))?;
        let sent = self.request(
            "PUT",
            url,
            vec![("Content-Type", "application/octet-stream".to_owned())],
            Body::Stream {
                reader,
                length: size,
            },
        );
        let response = match sent {
            Ok(response) => response,
            Err(error) if self.exists(Kind::Blobs, digest, size)? => {
                drop(error);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        if response.status != 201 {
            return fail("Registry blob upload did not complete.");
        }
        if !self.exists(Kind::Blobs, digest, size)? {
            return fail("Registry blob is absent after upload.");
        }
        Ok(())
    }

    pub fn push_manifest(
        &self,
        digest: &Digest,
        media: Manifest,
        manifest: &[u8],
    ) -> Result<(), CiError> {
        if sha256_hex(manifest) != digest.hex() {
            return fail("OCI manifest bytes are not the bytes identified by its digest.");
        }
        let size = manifest.len() as u64;
        if self.exists(Kind::Manifests, digest, size)? {
            return self.verify_manifest(digest, media, size);
        }
        let sent = self.request(
            "PUT",
            location::object(&self.target, Kind::Manifests, digest),
            vec![("Content-Type", media.media_type().to_owned())],
            Body::Bytes(manifest),
        );
        let response = match sent {
            Ok(response) => response,
            Err(error) if self.exists(Kind::Manifests, digest, size)? => {
                drop(error);
                return self.verify_manifest(digest, media, size);
            }
            Err(error) => return Err(error),
        };
        if response.status != 201 {
            return fail("Registry manifest upload did not complete.");
        }
        if response
            .header("docker-content-digest")
            .is_some_and(|header| header != digest.as_str())
        {
            return fail(
                "Registry response has a manifest digest that is different from the requested digest.",
            );
        }
        if !self.exists(Kind::Manifests, digest, size)? {
            return fail("Registry manifest is absent after upload.");
        }
        self.verify_manifest(digest, media, size)
    }

    pub fn verify_manifest(
        &self,
        digest: &Digest,
        media: Manifest,
        size: u64,
    ) -> Result<(), CiError> {
        let url = location::object(&self.target, Kind::Manifests, digest);
        self.read(url, digest, size, MANIFEST_ACCEPT, Some(media))
    }
}
