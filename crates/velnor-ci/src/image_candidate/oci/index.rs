// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::attestation::{names_reference, read_attestation};
use super::statement::{SLSA, SPDX};
use super::{
    BlobSource, Descriptor, INDEX_TYPE, MANIFEST_TYPE, Platform, amd64, check_content, check_index,
    check_referenced, descriptor, fail, read_image, read_metadata, record_blob,
};
use crate::error::CiError;
use crate::image_candidate::archive::Scanned;
use crate::image_candidate::hashing::sha256_hex;
use crate::image_candidate::json::{parse, uint};
use crate::image_publish::digest::Digest;
use crate::image_publish::media::Manifest;
use crate::image_publish::pins::Revision;
use crate::image_publish::plan::Blob;

const MAX_MANIFEST: u64 = 2 << 20;
const REFERENCE_TYPE: &str = "vnd.docker.reference.type";
const REFERENCE_DIGEST: &str = "vnd.docker.reference.digest";
const ATTESTATION: &str = "attestation-manifest";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attestations {
    Absent,
    Required,
}

impl From<bool> for Attestations {
    fn from(required: bool) -> Self {
        if required {
            Self::Required
        } else {
            Self::Absent
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub digest: Digest,
    pub size: u64,
    pub media: Manifest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub root: Object,
    pub children: Vec<Object>,
    pub blobs: Vec<Blob>,
}

fn object(described: &Descriptor, media: Manifest) -> Result<Object, CiError> {
    Ok(Object {
        digest: Digest::parse(&described.digest)?,
        size: described.size,
        media,
    })
}

fn limited(described: &Descriptor) -> Result<(), CiError> {
    if described.size > MAX_MANIFEST {
        return fail("OCI manifest exceeds its size limit.");
    }
    Ok(())
}

fn blobs_of(
    referenced: &BTreeMap<String, (u64, String)>,
    manifests: &BTreeSet<String>,
) -> Result<Vec<Blob>, CiError> {
    referenced
        .iter()
        .filter(|(hex, _)| !manifests.contains(*hex))
        .map(|(hex, (size, _))| {
            Ok(Blob {
                digest: Digest::parse(&format!("sha256:{hex}"))?,
                size: *size,
            })
        })
        .collect()
}

pub fn plan(
    scan: &Scanned,
    source: &dyn BlobSource,
    revision: &Revision,
    expect: Attestations,
) -> Result<Planned, CiError> {
    let root = check_index(scan, Platform::Optional)?;
    limited(&root.described)?;
    match root.described.media_type.as_str() {
        MANIFEST_TYPE if expect == Attestations::Required => {
            fail("OCI archive has no attestation manifests.")
        }
        MANIFEST_TYPE if root.platform.as_ref() != Some(&amd64()) => {
            fail("OCI archive platform is not linux/amd64.")
        }
        MANIFEST_TYPE => plain(scan, source, revision, root.described),
        INDEX_TYPE if expect == Attestations::Absent => {
            fail("OCI archive has attestation manifests but none were expected.")
        }
        INDEX_TYPE => attested(scan, source, revision, &root.described),
        _ => fail("OCI manifest media type is incorrect."),
    }
}

fn plain(
    scan: &Scanned,
    source: &dyn BlobSource,
    revision: &Revision,
    described: Descriptor,
) -> Result<Planned, CiError> {
    let image = read_image(scan, source, described)?;
    check_referenced(scan, &image.referenced)?;
    check_content(scan, source, &image, revision.as_str())?;
    let manifests = BTreeSet::from([image.described.hex.clone()]);
    Ok(Planned {
        root: object(&image.described, Manifest::Image)?,
        children: Vec::new(),
        blobs: blobs_of(&image.referenced, &manifests)?,
    })
}

struct Child {
    described: Descriptor,
    value: Value,
}

fn children(raw: &[u8]) -> Result<Vec<Child>, CiError> {
    let index = parse(raw, "OCI root index")?;
    let allowed = ["schemaVersion", "mediaType", "manifests", "annotations"];
    let known = index
        .as_object()
        .is_some_and(|map| map.keys().all(|key| allowed.contains(&key.as_str())));
    if !known
        || index.get("schemaVersion").and_then(uint) != Some(2)
        || index["mediaType"] != INDEX_TYPE
    {
        return fail("OCI root index is incorrect.");
    }
    let listed = index["manifests"]
        .as_array()
        .filter(|list| (2..=8).contains(&list.len()));
    let Some(listed) = listed else {
        return fail("OCI index must have two to eight manifests.");
    };
    let fields = ["mediaType", "digest", "size", "platform", "annotations"];
    let mut found = Vec::new();
    for value in listed {
        let described = descriptor(Some(value), "index child")?;
        if described.media_type != MANIFEST_TYPE {
            return fail("OCI index child is not an image manifest.");
        }
        if value
            .as_object()
            .is_none_or(|map| map.keys().any(|key| !fields.contains(&key.as_str())))
        {
            return fail("OCI index child has unknown fields.");
        }
        found.push(Child {
            described,
            value: value.clone(),
        });
    }
    Ok(found)
}

fn is_attestation(child: &Child) -> bool {
    child.value["annotations"][REFERENCE_TYPE] == ATTESTATION
}

fn attested(
    scan: &Scanned,
    source: &dyn BlobSource,
    revision: &Revision,
    described: &Descriptor,
) -> Result<Planned, CiError> {
    let Some(blob) = scan.blobs.get(&described.hex) else {
        return fail("OCI manifest blob is missing.");
    };
    if blob.size != described.size {
        return fail("OCI manifest size is not the same as its descriptor size.");
    }
    let raw = read_metadata(source, blob)?;
    if sha256_hex(&raw) != described.hex {
        return fail("OCI manifest blob has an incorrect digest.");
    }
    let (attestations, runtimes): (Vec<Child>, Vec<Child>) =
        children(&raw)?.into_iter().partition(is_attestation);
    let [runtime] = runtimes.as_slice() else {
        return fail("OCI index must have one runtime manifest.");
    };
    if runtime.value["platform"] != amd64() {
        return fail("OCI archive platform is not linux/amd64.");
    }
    limited(&runtime.described)?;
    let image = read_image(scan, source, runtime.described.clone())?;
    let mut referenced = image.referenced.clone();
    record_blob(
        &mut referenced,
        &described.hex,
        raw.len() as u64,
        INDEX_TYPE,
    )?;
    let mut manifests = BTreeSet::from([described.hex.clone(), runtime.described.hex.clone()]);
    let mut planned_children = vec![object(&runtime.described, Manifest::Image)?];
    let mut predicates = Vec::new();
    for child in &attestations {
        let unknown = json!({"architecture": "unknown", "os": "unknown"});
        let reference = child.value["annotations"][REFERENCE_DIGEST]
            .as_str()
            .unwrap_or_default();
        if child.value["platform"] != unknown {
            return fail("OCI attestation platform is incorrect.");
        }
        names_reference(&runtime.described, reference)?;
        if !manifests.insert(child.described.hex.clone()) {
            continue;
        }
        limited(&child.described)?;
        let read = read_attestation(scan, source, &child.described, &runtime.described, revision)?;
        for (hex, (size, media)) in &read.referenced {
            record_blob(&mut referenced, hex, *size, media)?;
        }
        predicates.extend(read.predicates);
        planned_children.push(object(&child.described, Manifest::Image)?);
    }
    if !predicates.iter().any(|predicate| predicate == SLSA) {
        return fail("OCI archive has no provenance attestation.");
    }
    if !predicates.iter().any(|predicate| predicate == SPDX) {
        return fail("OCI archive has no SBOM attestation.");
    }
    check_referenced(scan, &referenced)?;
    check_content(scan, source, &image, revision.as_str())?;
    for (hex, _) in referenced
        .iter()
        .filter(|(hex, _)| !manifests.contains(*hex))
    {
        if scan.blobs[hex].sha != *hex {
            return fail(
                "OCI blob bytes are not the same as the bytes identified by their descriptor.",
            );
        }
    }
    Ok(Planned {
        root: object(described, Manifest::Index)?,
        children: planned_children,
        blobs: blobs_of(&referenced, &manifests)?,
    })
}
