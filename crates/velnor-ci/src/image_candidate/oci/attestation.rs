// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::statement::{Predicate, Statement, judge, names_runtime_manifest};
use super::{BlobSource, Descriptor, MANIFEST_TYPE, descriptor, fail, read_metadata, record_blob};
use crate::error::CiError;
use crate::image_candidate::archive::{Blob, Scanned};
use crate::image_candidate::hashing::sha256_hex;
use crate::image_candidate::json::{parse, uint};
use crate::image_publish::pins::Revision;

const ARTIFACT_TYPE: &str = "application/vnd.docker.attestation.manifest.v1+json";
const EMPTY_TYPE: &str = "application/vnd.oci.empty.v1+json";
const IN_TOTO: &str = "application/vnd.in-toto+json";
const PREDICATE: &str = "in-toto.io/predicate-type";
// BuildKit emits one or two statements per attestation manifest; more is hostile.
const MAX_LAYERS: usize = 8;
const NAMES_OTHER: &str = "OCI attestation does not name the runtime manifest.";

pub(super) struct Attestation {
    pub(super) referenced: BTreeMap<String, (u64, String)>,
    pub(super) predicates: Vec<String>,
}

pub(super) fn names_reference(runtime: &Descriptor, digest: &str) -> Result<(), CiError> {
    if digest == runtime.digest {
        Ok(())
    } else {
        fail(NAMES_OTHER)
    }
}

pub(super) fn listed<'a>(scan: &'a Scanned, described: &Descriptor) -> Result<&'a Blob, CiError> {
    let Some(blob) = scan.blobs.get(&described.hex) else {
        return fail("OCI manifest blob is missing.");
    };
    if blob.size != described.size {
        return fail("OCI manifest size is not the same as its descriptor size.");
    }
    Ok(blob)
}

fn read_statement(
    scan: &Scanned,
    source: &dyn BlobSource,
    entry: &Descriptor,
    predicate: Predicate,
) -> Result<Statement, CiError> {
    let Some(blob) = scan.blobs.get(&entry.hex) else {
        return fail("OCI archive has missing or unreferenced blobs.");
    };
    if blob.size != entry.size {
        return fail("OCI blob size is not the same as its descriptor size.");
    }
    let raw = read_metadata(source, blob)?;
    if sha256_hex(&raw) != entry.hex {
        return fail(
            "OCI blob bytes are not the same as the bytes identified by their descriptor.",
        );
    }
    let body = parse(&raw, "OCI attestation statement")?;
    Statement::parse(&body, predicate).map_err(|refusal| CiError::new(refusal.message()))
}

pub(super) fn read_attestation(
    scan: &Scanned,
    source: &dyn BlobSource,
    described: &Descriptor,
    runtime: &Descriptor,
    revision: &Revision,
) -> Result<Attestation, CiError> {
    let blob = listed(scan, described)?;
    let raw = read_metadata(source, blob)?;
    if sha256_hex(&raw) != described.hex {
        return fail("OCI manifest blob has an incorrect digest.");
    }
    let manifest = parse(&raw, "OCI attestation manifest")?;
    let allowed = [
        "schemaVersion",
        "mediaType",
        "artifactType",
        "config",
        "layers",
        "subject",
        "annotations",
    ];
    let known = manifest
        .as_object()
        .is_some_and(|map| map.keys().all(|key| allowed.contains(&key.as_str())));
    if !known
        || manifest.get("schemaVersion").and_then(uint) != Some(2)
        || manifest["mediaType"] != MANIFEST_TYPE
        || manifest["artifactType"] != ARTIFACT_TYPE
    {
        return fail("OCI attestation manifest is incorrect.");
    }
    let subject = &manifest["subject"];
    if !names_runtime_manifest(subject, &runtime.digest, runtime.size) {
        return fail(NAMES_OTHER);
    }
    let config = descriptor(manifest.get("config"), "attestation config")?;
    if config.media_type != EMPTY_TYPE || config.size != 2 || config.hex != sha256_hex(b"{}") {
        return fail("OCI attestation configuration is incorrect.");
    }
    let layers = manifest["layers"]
        .as_array()
        .filter(|layers| !layers.is_empty());
    let Some(layers) = layers else {
        return fail("OCI attestation manifest is incorrect.");
    };
    let mut referenced = BTreeMap::new();
    record_blob(
        &mut referenced,
        &described.hex,
        raw.len() as u64,
        MANIFEST_TYPE,
    )?;
    record_blob(
        &mut referenced,
        &config.hex,
        config.size,
        &config.media_type,
    )?;
    if layers.len() > MAX_LAYERS {
        return fail("OCI attestation manifest has too many layers.");
    }
    let mut entries = Vec::with_capacity(layers.len());
    for layer in layers {
        let entry = descriptor(Some(layer), "attestation layer")?;
        if entry.media_type != IN_TOTO {
            return fail("OCI attestation layer media type is incorrect.");
        }
        let annotation = layer["annotations"][PREDICATE].as_str().unwrap_or_default();
        let Some(predicate) = Predicate::from_url(annotation) else {
            return fail("OCI attestation predicate type is not allowed.");
        };
        if entries
            .iter()
            .any(|(seen, _): &(Descriptor, Predicate)| seen.hex == entry.hex)
        {
            return fail("OCI attestation manifest repeats a layer descriptor.");
        }
        record_blob(&mut referenced, &entry.hex, entry.size, &entry.media_type)?;
        entries.push((entry, predicate));
    }
    let mut statements = Vec::with_capacity(entries.len());
    for (entry, predicate) in entries {
        statements.push(read_statement(scan, source, &entry, predicate)?);
    }
    judge(&statements, &runtime.hex, revision)
        .map_err(|refusal| CiError::new(refusal.message()))?;
    let predicates = statements
        .iter()
        .map(|statement| statement.predicate.url().to_owned())
        .collect();
    Ok(Attestation {
        referenced,
        predicates,
    })
}
