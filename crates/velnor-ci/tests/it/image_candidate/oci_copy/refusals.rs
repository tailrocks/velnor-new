// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::archive::{Archive, INDEX, REAL, digest};
use super::harness::{Job, REVISION, Rig};
use super::model::{Built, Model};

const SLSA: &str = "https://slsa.dev/provenance/v1";
const SPDX: &str = "https://spdx.dev/Document";
const PREDICATE: &str = "in-toto.io/predicate-type";
const WRONG_REVISION: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

struct Row {
    label: &'static str,
    bytes: Vec<u8>,
    attested: bool,
    revision: &'static str,
    message: &'static str,
}

fn row(label: &'static str, message: &'static str, bytes: Vec<u8>) -> Row {
    Row {
        label,
        bytes,
        attested: true,
        revision: REVISION,
        message,
    }
}

fn modelled(label: &'static str, message: &'static str, edit: impl FnOnce(&mut Model)) -> Row {
    let mut model = Model::real();
    edit(&mut model);
    row(label, message, model.rebuilt().bytes())
}

fn built(
    label: &'static str,
    message: &'static str,
    edit: impl FnOnce(&mut Archive, &Built),
) -> Row {
    let base = Model::real().build();
    let mut archive = base.archive.clone();
    edit(&mut archive, &base);
    row(label, message, archive.bytes())
}

fn children(model: &Model) -> Vec<Value> {
    model.root["manifests"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn index_json(archive: &Archive, manifests: impl FnOnce(Value) -> Value) -> Vec<u8> {
    let mut index: Value = serde_json::from_slice(&archive.get("index.json")).unwrap_or_default();
    index["manifests"] = manifests(index["manifests"][0].clone());
    index.to_string().into_bytes()
}

fn archive_rows() -> Vec<Row> {
    vec![
        built(
            "empty config bytes that do not match their key",
            "OCI blob bytes are not the same as the bytes identified by their descriptor.",
            |archive, _| {
                let name = Archive::blob_name(&digest(b"{}"));
                archive.set(&name, b"|}");
            },
        ),
        built(
            "an unreferenced blob",
            "OCI archive has missing or unreferenced blobs.",
            |archive, _| {
                archive.add_blob(b"smuggled");
            },
        ),
        built(
            "a missing child manifest",
            "OCI manifest blob is missing.",
            |archive, base| {
                archive.remove(&Archive::blob_name(&base.attestation));
            },
        ),
        built(
            "a missing layer blob",
            "OCI archive has missing or unreferenced blobs.",
            |archive, base| archive.remove(&Archive::blob_name(&base.layers[0])),
        ),
        modelled(
            "a layer whose descriptor size differs from the blob",
            "OCI blob size is not the same as its descriptor size.",
            |model| model.layer_size = Some(1),
        ),
        built(
            "two descriptors in index.json",
            "OCI index must select one platform manifest.",
            |archive, _| {
                let doubled = index_json(archive, |entry| json!([entry.clone(), entry]));
                archive.set("index.json", &doubled);
            },
        ),
        built(
            "no descriptor in index.json",
            "OCI index must select one platform manifest.",
            |archive, _| {
                let emptied = index_json(archive, |_| json!([]));
                archive.set("index.json", &emptied);
            },
        ),
        built(
            "another layout version",
            "Unsupported OCI layout version.",
            |archive, _| {
                archive.set("oci-layout", br#"{"imageLayoutVersion":"1.1.0"}"#);
            },
        ),
    ]
}

fn graph_rows() -> Vec<Row> {
    let other = digest(b"another manifest");
    vec![
        modelled(
            "a nested index",
            "OCI index child is not an image manifest.",
            |model| {
                model.root["manifests"][0]["mediaType"] = json!(INDEX);
            },
        ),
        modelled(
            "two runtime manifests",
            "OCI index must have one runtime manifest.",
            |model| {
                let mut again = model.root["manifests"][0].clone();
                again["annotations"] = json!({});
                model.root["manifests"] = Value::Array([children(model), vec![again]].concat());
            },
        ),
        modelled(
            "a runtime that is not linux/amd64",
            "OCI archive platform is not linux/amd64.",
            |model| model.root["manifests"][0]["platform"]["architecture"] = json!("arm64"),
        ),
        modelled(
            "a runtime config that is not linux/amd64",
            "OCI image configuration platform is not linux/amd64.",
            |model| model.config["architecture"] = json!("arm64"),
        ),
        modelled(
            "an attestation annotation naming another digest",
            "OCI attestation does not name the runtime manifest.",
            |model| model.reference = Some(other.clone()),
        ),
        modelled(
            "an attestation subject naming another digest",
            "OCI attestation does not name the runtime manifest.",
            |model| model.subject = Some(other.clone()),
        ),
        modelled(
            "an unknown predicate type",
            "OCI attestation predicate type is not allowed.",
            |model| {
                model.att_layers[0].0["annotations"][PREDICATE] = json!("https://example.com/evil");
            },
        ),
        modelled(
            "an attestation layer that is not in-toto",
            "OCI attestation layer media type is incorrect.",
            |model| model.att_layers[0].0["mediaType"] = json!("application/octet-stream"),
        ),
        modelled(
            "no provenance beside the SBOM",
            "OCI SBOM attestation is not bound to the source commit.",
            |model| {
                model
                    .att_layers
                    .retain(|(layer, _)| layer["annotations"][PREDICATE] != SLSA);
            },
        ),
        modelled("no SBOM", "OCI archive has no SBOM attestation.", |model| {
            model
                .att_layers
                .retain(|(layer, _)| layer["annotations"][PREDICATE] != SPDX);
        }),
        modelled(
            "an attestation descriptor repeated with another size",
            "OCI manifest size is not the same as its descriptor size.",
            |model| model.repeat_size = Some(1),
        ),
        modelled(
            "an attestation entry that points at the runtime manifest",
            "OCI attestation entry is not an attestation manifest.",
            |model| model.runtime_as_attestation = true,
        ),
        modelled(
            "one child",
            "OCI index must have two to eight manifests.",
            |model| {
                model.root["manifests"] = json!([model.root["manifests"][0].clone()]);
            },
        ),
    ]
}

fn input_rows() -> Vec<Row> {
    let plain = row(
        "attestations required of a plain archive",
        "OCI archive has no attestation manifests.",
        Model::plain().rebuilt().bytes(),
    );
    let mut unexpected = row(
        "attestations not expected of an attested archive",
        "OCI archive has attestation manifests but none were expected.",
        REAL.to_vec(),
    );
    unexpected.attested = false;
    let mut revision = row(
        "a revision other than the label",
        "OCI image configuration revision label is not the source commit.",
        Model::plain().rebuilt().bytes(),
    );
    revision.revision = WRONG_REVISION;
    revision.attested = false;
    let mut provenance = row(
        "a revision other than the provenance",
        "OCI provenance revision is not the source commit.",
        REAL.to_vec(),
    );
    provenance.revision = WRONG_REVISION;
    vec![plain, unexpected, revision, provenance]
}

fn rows() -> Vec<Row> {
    archive_rows()
        .into_iter()
        .chain(graph_rows())
        .chain(input_rows())
        .collect()
}

#[test]
fn an_archive_that_breaks_the_graph_rules_is_refused_before_any_request() {
    for (label, bytes) in [
        ("real", REAL.to_vec()),
        ("rebuilt", Model::real().rebuilt().bytes()),
    ] {
        let rig = Rig::new(label);
        let outcome = rig.push(&Job::new(&bytes).attested());
        assert!(
            outcome.result.is_ok(),
            "control {label}: {}",
            outcome.report()
        );
    }
    for row in rows() {
        let rig = Rig::new("row");
        let mut job = Job::new(&row.bytes).revision(row.revision);
        job.attestations = row.attested;
        let sealed = rig.seal(&job);
        assert_eq!(
            sealed.result,
            Err(row.message.to_owned()),
            "seal: {}",
            row.label
        );
        assert_eq!(sealed.output, "", "seal: {}", row.label);
        let outcome = rig.push(&job);
        assert_eq!(outcome.result, Err(row.message.to_owned()), "{}", row.label);
        assert_eq!(rig.requests(), 0, "{}", row.label);
        assert_eq!(outcome.output, "", "{}", row.label);
    }
}
