// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_ci::image_candidate::hashing::sha256_hex;

use super::archive::{Model, REAL};
use super::harness::{Job, Rig};

const SLSA: &str = "https://slsa.dev/provenance/v1";
const SPDX: &str = "https://spdx.dev/Document";
const PREDICATE: &str = "in-toto.io/predicate-type";
const NOT_JSON: &str = "OCI attestation statement JSON has an incorrect format.";
const INCORRECT: &str = "OCI attestation statement is incorrect.";
const OTHER_IMAGE: &str = "OCI attestation statement names another image.";

fn statement(model: &mut Model, predicate: &str, edit: impl FnOnce(&mut Value)) {
    let layer = model
        .att_layers
        .iter_mut()
        .find(|(descriptor, _)| descriptor["annotations"][PREDICATE] == predicate);
    let Some((_, data)) = layer else {
        unreachable!("the archive has a {predicate} layer");
    };
    let mut body: Value = serde_json::from_slice(data).unwrap_or_else(|e| unreachable!("{e}"));
    edit(&mut body);
    *data = body.to_string().into_bytes();
}

fn runtime_hex(model: &Model) -> String {
    let built = model.build().archive;
    let root: Value = serde_json::from_slice(&built.blob(&built.root_digest()))
        .unwrap_or_else(|e| unreachable!("{e}"));
    root["manifests"][0]["digest"]
        .as_str()
        .unwrap_or_default()
        .trim_start_matches("sha256:")
        .to_owned()
}

fn subject(hex: &str) -> Value {
    json!([{"name": "image", "digest": {"sha256": hex}}])
}

fn rows() -> Vec<(&'static str, &'static str, Model)> {
    let runtime = runtime_hex(&Model::real());
    let foreign = sha256_hex(b"another image");
    let mut rows = Vec::new();

    let mut model = Model::real();
    model.att_layers[0].1 = b"not json".to_vec();
    rows.push(("a body that is not JSON", NOT_JSON, model));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| {
        body["_type"] = json!("https://in-toto.io/Statement/v0.1");
    });
    rows.push(("a statement of another type", INCORRECT, model));

    let mut model = Model::real();
    statement(&mut model, SPDX, |body| {
        body["predicateType"] = json!(SLSA);
    });
    rows.push((
        "a predicateType other than the layer annotation",
        INCORRECT,
        model,
    ));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| {
        body.as_object_mut().map(|map| map.remove("subject"));
    });
    rows.push(("a statement without a subject", INCORRECT, model));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| body["subject"] = subject(&foreign));
    rows.push(("a subject naming another image", OTHER_IMAGE, model));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| {
        body["subject"] = json!([{"name": "image", "digest": {"sha512": "ab"}}]);
    });
    rows.push(("a subject without a sha256 digest", OTHER_IMAGE, model));

    let mut model = Model::real();
    statement(&mut model, SPDX, |body| {
        body["subject"] = json!([
            {"name": "image", "digest": {"sha256": runtime}},
            {"name": "other", "digest": {"sha256": foreign}},
        ]);
    });
    rows.push((
        "a subject that also names another image",
        OTHER_IMAGE,
        model,
    ));
    rows
}

#[test]
fn an_attestation_that_is_not_a_statement_about_the_runtime_image_is_refused_by_seal_and_push() {
    let runtime = runtime_hex(&Model::real());
    let mut named = Model::real();
    for predicate in [SLSA, SPDX] {
        statement(&mut named, predicate, |body| {
            body["subject"] = subject(&runtime);
        });
    }
    for (label, bytes) in [
        ("the real archive", REAL.to_vec()),
        (
            "a subject naming the runtime image",
            named.rebuilt().bytes(),
        ),
    ] {
        let rig = Rig::new("statement-control");
        let sealed = rig.seal(&Job::new(&bytes).attested());
        assert!(sealed.result.is_ok(), "{label}: {}", sealed.report());
        let pushed = rig.push(&Job::new(&bytes).attested());
        assert!(pushed.result.is_ok(), "{label}: {}", pushed.report());
    }

    for (label, message, model) in rows() {
        let bytes = model.rebuilt().bytes();
        let rig = Rig::new("statement-row");
        let sealed = rig.seal(&Job::new(&bytes).attested());
        assert_eq!(sealed.result, Err(message.to_owned()), "seal: {label}");
        assert_eq!(sealed.output, "", "seal: {label}");
        let pushed = rig.push(&Job::new(&bytes).attested());
        assert_eq!(pushed.result, Err(message.to_owned()), "push: {label}");
        assert_eq!(pushed.output, "", "push: {label}");
        assert_eq!(rig.requests(), 0, "{label}");
    }
}
