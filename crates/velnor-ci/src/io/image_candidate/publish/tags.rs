// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::registry::{MANIFEST_ACCEPT, Registry, fail};
use super::transport::Body;
use crate::error::CiError;
use crate::image_publish::digest::Digest;
use crate::image_publish::location;
use crate::image_publish::media::Manifest;
use crate::image_publish::target::Tag;

impl Registry<'_> {
    pub fn tag_digest(&self, tag: &Tag) -> Result<Option<Digest>, CiError> {
        let headers = vec![("Accept", MANIFEST_ACCEPT.to_owned())];
        let url = location::tagged(&self.target, tag);
        let response = self.request("HEAD", url, headers, Body::Empty)?;
        if response.status == 404 {
            return Ok(None);
        }
        let digest = response.header("docker-content-digest").map(Digest::parse);
        match (response.status, digest) {
            (200, Some(Ok(digest))) => Ok(Some(digest)),
            _ => fail("Registry tag HEAD verification failed."),
        }
    }

    pub fn put_tag(
        &self,
        tag: &Tag,
        digest: &Digest,
        media: Manifest,
        manifest: &[u8],
    ) -> Result<(), CiError> {
        let sent = self.request(
            "PUT",
            location::tagged(&self.target, tag),
            vec![("Content-Type", media.media_type().to_owned())],
            Body::Bytes(manifest),
        );
        let response = match sent {
            Ok(response) => response,
            Err(error) if self.tag_digest(tag)?.as_ref() == Some(digest) => {
                drop(error);
                return self.verify_tag(tag, digest, media, manifest.len() as u64);
            }
            Err(error) => return Err(error),
        };
        if response.status != 201 {
            return fail("Registry tag upload did not complete.");
        }
        if response
            .header("docker-content-digest")
            .is_some_and(|header| header != digest.as_str())
        {
            return fail("Registry response has a tag digest that is different from the root.");
        }
        self.verify_tag(tag, digest, media, manifest.len() as u64)
    }

    pub fn verify_tag(
        &self,
        tag: &Tag,
        digest: &Digest,
        media: Manifest,
        size: u64,
    ) -> Result<(), CiError> {
        if self.tag_digest(tag)?.as_ref() != Some(digest) {
            return fail("Registry tag does not name the pushed digest.");
        }
        let url = location::tagged(&self.target, tag);
        self.read(url, digest, size, MANIFEST_ACCEPT, Some(media))
    }
}
