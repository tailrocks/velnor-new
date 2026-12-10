// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_ci::image_candidate::hashing::sha256_hex;

use crate::image_candidate::fixture::{header_mode, tar_members};

pub(crate) const REAL: &[u8] = include_bytes!("../../data/oci_copy/buildkit-0.35.1-attested.tar");
pub(crate) const REAL_PLAIN: &[u8] =
    include_bytes!("../../data/oci_copy/buildkit-0.35.1-plain.tar");
pub(crate) const MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
pub(crate) const INDEX: &str = "application/vnd.oci.image.index.v1+json";

pub(crate) fn digest(data: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(data))
}

pub(super) fn json_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_else(|e| unreachable!("{e}"))
}

fn octal(field: &[u8]) -> usize {
    let text: String = field
        .iter()
        .take_while(|byte| **byte != 0 && **byte != b' ')
        .map(|byte| char::from(*byte))
        .collect();
    usize::from_str_radix(&text, 8).unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Archive {
    pub(crate) entries: Vec<(String, Vec<u8>)>,
}

impl Archive {
    pub(crate) fn unpack(bytes: &[u8]) -> Self {
        let mut entries = Vec::new();
        let mut at = 0;
        while at + 512 <= bytes.len() && bytes[at..at + 512].iter().any(|byte| *byte != 0) {
            let block = &bytes[at..at + 512];
            let name_end = block[..100]
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(100);
            let name = String::from_utf8_lossy(&block[..name_end]).into_owned();
            let size = octal(&block[124..136]);
            at += 512;
            entries.push((name, bytes[at..at + size].to_vec()));
            at += size.div_ceil(512) * 512;
        }
        Self { entries }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        tar_members(
            self.entries
                .iter()
                .map(|(name, data)| {
                    let kind = if name.ends_with('/') { b'5' } else { b'0' };
                    let mut out = header_mode(name, data.len(), kind, 0o644);
                    out.extend_from_slice(data);
                    out.resize(out.len().div_ceil(512) * 512, 0);
                    out
                })
                .collect(),
        )
    }

    pub(crate) fn get(&self, name: &str) -> Vec<u8> {
        self.entries
            .iter()
            .find(|(known, _)| known == name)
            .map_or_else(Vec::new, |(_, data)| data.clone())
    }

    pub(crate) fn set(&mut self, name: &str, data: &[u8]) {
        match self.entries.iter_mut().find(|(known, _)| known == name) {
            Some((_, slot)) => *slot = data.to_vec(),
            None => self.entries.push((name.to_owned(), data.to_vec())),
        }
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.entries.retain(|(known, _)| known != name);
    }

    pub(crate) fn blob_name(digest: &str) -> String {
        format!("blobs/sha256/{}", digest.trim_start_matches("sha256:"))
    }

    pub(crate) fn blob(&self, digest: &str) -> Vec<u8> {
        self.get(&Self::blob_name(digest))
    }

    pub(crate) fn add_blob(&mut self, data: &[u8]) -> String {
        let id = digest(data);
        self.set(&Self::blob_name(&id), data);
        id
    }

    pub(crate) fn blobs(&self) -> Vec<(String, Vec<u8>)> {
        self.entries
            .iter()
            .filter_map(|(name, data)| {
                let hex = name.strip_prefix("blobs/sha256/")?;
                (!hex.is_empty()).then(|| (format!("sha256:{hex}"), data.clone()))
            })
            .collect()
    }

    pub(crate) fn root_digest(&self) -> String {
        let index: Value =
            serde_json::from_slice(&self.get("index.json")).unwrap_or_else(|e| unreachable!("{e}"));
        index["manifests"][0]["digest"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn manifests(&self) -> Vec<(String, Vec<u8>, String)> {
        self.blobs()
            .into_iter()
            .filter_map(|(id, data)| {
                let media = serde_json::from_slice::<Value>(&data)
                    .ok()?
                    .get("mediaType")?
                    .as_str()?
                    .to_owned();
                [MANIFEST, INDEX]
                    .contains(&media.as_str())
                    .then_some((id, data, media))
            })
            .collect()
    }

    pub(crate) fn plain_blobs(&self) -> Vec<(String, Vec<u8>)> {
        let manifests: Vec<String> = self.manifests().into_iter().map(|(id, ..)| id).collect();
        self.blobs()
            .into_iter()
            .filter(|(id, _)| !manifests.contains(id))
            .collect()
    }
}

