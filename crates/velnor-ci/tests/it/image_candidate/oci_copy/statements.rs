// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_ci::image_candidate::hashing::sha256_hex;

use super::archive::REAL;
use super::model::{Model, SubjectSize};
use super::harness::{Job, REVISION as COMMIT, Rig};

const SLSA: &str = "https://slsa.dev/provenance/v1";
const SPDX: &str = "https://spdx.dev/Document";
const PREDICATE: &str = "in-toto.io/predicate-type";
const NOT_JSON: &str = "OCI attestation statement JSON has an incorrect format.";
const INCORRECT: &str = "OCI attestation statement is incorrect.";
const OTHER_IMAGE: &str = "OCI attestation statement names another image.";
const UNBOUND: &str = "OCI SBOM attestation is not bound to the source commit.";
const NAMES_OTHER: &str = "OCI attestation does not name the runtime manifest.";
const REVISION: &str = "OCI provenance revision is not the source commit.";
const LABEL: &str = "label:org.opencontainers.image.revision";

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

fn recorded(body: &mut Value, commit: Option<&Value>, root_too: bool) {
    let mut paths = vec!["/predicate/buildDefinition/externalParameters/request/args"];
    if root_too {
        paths.push("/predicate/buildDefinition/externalParameters/request/root/request/args");
    }
    for path in paths {
        let Some(args) = body.pointer_mut(path).and_then(Value::as_object_mut) else {
            unreachable!("the real provenance has {path}");
        };
        match commit {
            Some(commit) => args.insert(LABEL.to_owned(), commit.clone()),
            None => args.remove(LABEL),
        };
    }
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
    statement(&mut model, SLSA, |body| {
        body["subject"] = json!({"name": "image", "digest": {"sha256": runtime}});
    });
    rows.push(("a subject that is not a list", INCORRECT, model));

    let mut model = Model::real();
    statement(&mut model, SPDX, |body| body["subject"] = subject(&foreign));
    rows.push(("an SBOM naming another image", OTHER_IMAGE, model));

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

fn revision_rows() -> Vec<(&'static str, &'static str, Model)> {
    let other = "b".repeat(40);
    let mut rows = Vec::new();
    let mut model = Model::real();
    statement(&mut model, SLSA, |body| {
        body["subject"] = json!([]);
        recorded(body, Some(&json!(other)), false);
    });
    rows.push((
        "an empty subject and another recorded commit",
        REVISION,
        model,
    ));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| {
        body["subject"] = json!([]);
        recorded(body, Some(&json!(other)), true);
    });
    rows.push((
        "provenance of another build with an empty subject",
        REVISION,
        model,
    ));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| recorded(body, None, true));
    rows.push(("provenance that records no commit", REVISION, model));

    let mut model = Model::real();
    statement(&mut model, SLSA, |body| body["predicate"] = json!({}));
    rows.push(("provenance without build parameters", REVISION, model));

    for (label, commit) in [
        ("a short commit", json!("aaaaaaa")),
        ("an uppercase commit", json!("A".repeat(40))),
        (
            "a commit with a trailing newline",
            json!(format!("{COMMIT}\n")),
        ),
        ("a commit in a list", json!([COMMIT])),
        ("a null commit", Value::Null),
    ] {
        let mut model = Model::real();
        statement(&mut model, SLSA, |body| {
            recorded(body, Some(&commit), true);
        });
        rows.push((label, REVISION, model));
    }

    let mut model = Model::real();
    let Some((layer, data)) = model
        .att_layers
        .iter()
        .find(|(descriptor, _)| descriptor["annotations"][PREDICATE] == SLSA)
        .cloned()
    else {
        unreachable!("the archive has a {SLSA} layer");
    };
    let mut second: Value = serde_json::from_slice(&data).unwrap_or_else(|e| unreachable!("{e}"));
    recorded(&mut second, Some(&json!(other)), true);
    model.att_layers.push((layer, second.to_string().into_bytes()));
    rows.push(("a second provenance of another commit", REVISION, model));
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
    let mut unnamed = Model::real();
    statement(&mut unnamed, SLSA, |body| {
        body["subject"] = json!([]);
        recorded(body, Some(&json!(COMMIT)), true);
    });
    for (label, bytes) in [
        ("the real archive", REAL.to_vec()),
        (
            "a subject naming the runtime image",
            named.rebuilt().bytes(),
        ),
        (
            "an empty subject and the source commit (the documented limit)",
            unnamed.rebuilt().bytes(),
        ),
    ] {
        let rig = Rig::new("statement-control");
        let sealed = rig.seal(&Job::new(&bytes).attested());
        assert!(sealed.result.is_ok(), "{label}: {}", sealed.report());
        let pushed = rig.push(&Job::new(&bytes).attested());
        assert!(pushed.result.is_ok(), "{label}: {}", pushed.report());
    }

    refuse(rows());
}

#[test]
fn provenance_that_does_not_record_the_source_commit_is_refused_by_seal_and_push() {
    refuse(revision_rows());
}

fn refuse(rows: Vec<(&'static str, &'static str, Model)>) {
    for (label, message, model) in rows {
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

#[test]
fn an_sbom_outside_the_manifest_of_a_passing_provenance_is_refused() {
    let mut model = Model::real();
    model.sbom_only = true;
    refuse(vec![("an SBOM in a manifest of its own", UNBOUND, model)]);
}

#[test]
fn an_attestation_subject_without_the_whole_runtime_size_is_refused() {
    let mut rows = Vec::new();
    for (label, size) in [
        ("a subject without a size", SubjectSize::Missing),
        (
            "a subject size that is a string",
            SubjectSize::Is(json!("476")),
        ),
        (
            "a subject size that is fractional",
            SubjectSize::Is(json!(476.5)),
        ),
        (
            "a subject size that is negative",
            SubjectSize::Is(json!(-476)),
        ),
        (
            "a subject size written as a float",
            SubjectSize::Whole,
        ),
        (
            "a subject size of another whole number",
            SubjectSize::Is(json!(1)),
        ),
    ] {
        let mut model = Model::real();
        model.subject_size = size;
        rows.push((label, NAMES_OTHER, model));
    }
    refuse(rows);
}
