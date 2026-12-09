// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::{BlobSource, Descriptor, MANIFEST_TYPE, descriptor, fail, read_metadata, record_blob};
use crate::error::CiError;
use crate::image_candidate::archive::Scanned;
use crate::image_candidate::hashing::sha256_hex;
use crate::image_candidate::json::{parse, uint};
use serde_json::Value;

pub(super) const SLSA: &str = "https://slsa.dev/provenance/v1";
pub(super) const SPDX: &str = "https://spdx.dev/Document";
const ARTIFACT_TYPE: &str = "application/vnd.docker.attestation.manifest.v1+json";
const EMPTY_TYPE: &str = "application/vnd.oci.empty.v1+json";
const IN_TOTO: &str = "application/vnd.in-toto+json";
const PREDICATE: &str = "in-toto.io/predicate-type";
const NAMES_OTHER: &str = "OCI attestation does not name the runtime manifest.";
const STATEMENT: &str = "https://in-toto.io/Statement/v1";
const STATEMENT_INCORRECT: &str = "OCI attestation statement is incorrect.";
const STATEMENT_OTHER_IMAGE: &str = "OCI attestation statement names another image.";
const PROVENANCE_REVISION: &str = "OCI provenance revision is not the source commit.";
const REVISION_ARG: &str = "label:org.opencontainers.image.revision";

pub(super) struct Attestation {
    pub(super) referenced: BTreeMap<String, (u64, String)>,
    pub(super) predicates: Vec<String>,
}

pub(super) fn names(
    runtime: &Descriptor,
    digest: &str,
    size: &serde_json::Value,
) -> Result<(), CiError> {
    if digest == runtime.digest && uint(size).is_none_or(|size| size == runtime.size) {
        Ok(())
    } else {
        fail(NAMES_OTHER)
    }
}

fn check_statement(
    scan: &Scanned,
    source: &dyn BlobSource,
    entry: &Descriptor,
    predicate: &str,
    runtime: &Descriptor,
    revision: &str,
) -> Result<(), CiError> {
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
    let statement = parse(&raw, "OCI attestation statement")?;
    let Some(subjects) = statement["subject"].as_array() else {
        return fail(STATEMENT_INCORRECT);
    };
    if statement["_type"] != STATEMENT || statement["predicateType"] != predicate {
        return fail(STATEMENT_INCORRECT);
    }
    let names_runtime = |subject: &Value| subject["digest"]["sha256"] == runtime.hex.as_str();
    if !subjects.iter().all(names_runtime) {
        return fail(STATEMENT_OTHER_IMAGE);
    }
    let recorded = &statement["predicate"]["buildDefinition"]["externalParameters"]["request"]["args"]
        [REVISION_ARG];
    if predicate == SLSA && recorded != revision {
        return fail(PROVENANCE_REVISION);
    }
    Ok(())
}

pub(super) fn read_attestation(
    scan: &Scanned,
    source: &dyn BlobSource,
    described: &Descriptor,
    runtime: &Descriptor,
    revision: &str,
) -> Result<Attestation, CiError> {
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
    names(
        runtime,
        subject["digest"].as_str().unwrap_or_default(),
        &subject["size"],
    )?;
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
    let mut predicates = Vec::new();
    for layer in layers {
        let entry = descriptor(Some(layer), "attestation layer")?;
        if entry.media_type != IN_TOTO {
            return fail("OCI attestation layer media type is incorrect.");
        }
        let predicate = layer["annotations"][PREDICATE].as_str().unwrap_or_default();
        if ![SLSA, SPDX].contains(&predicate) {
            return fail("OCI attestation predicate type is not allowed.");
        }
        record_blob(&mut referenced, &entry.hex, entry.size, &entry.media_type)?;
        check_statement(scan, source, &entry, predicate, runtime, revision)?;
        predicates.push(predicate.to_owned());
    }
    Ok(Attestation {
        referenced,
        predicates,
    })
}
