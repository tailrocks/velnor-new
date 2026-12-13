// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::archive::{Archive, digest, json_bytes};
use super::harness::{Job, REVISION, Rig};
use super::model::Model;

const FOLDED: &str = "JSON object has keys that differ only in case";
const NON_ASCII: &str = "JSON object key is not ASCII";
const NON_ASCII_ESCAPES: [&str; 11] = [
    r"\u017f", r"\u212a", r"\u00df", r"\u0131", r"\u0130", r"\ufb05", r"\ufb06", r"\u0390",
    r"\u1fd3", r"\u03b0", r"\u1fe3",
];
const OTHER_REVISION: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn with_config_tail(tail: &str) -> Vec<u8> {
    let model = Model::plain();
    let mut archive = model.rebuilt();
    let base = json_bytes(&model.config);
    let old_config = digest(&base);
    let mut text = String::from_utf8(base).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(text.pop(), Some('}'));
    text.push(',');
    text.push_str(tail);
    text.push('}');

    let mut index: Value =
        serde_json::from_slice(&archive.get("index.json")).unwrap_or_else(|e| unreachable!("{e}"));
    let runtime_id = index["manifests"][0]["digest"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let mut runtime: Value =
        serde_json::from_slice(&archive.blob(&runtime_id)).unwrap_or_else(|e| unreachable!("{e}"));
    archive.remove(&Archive::blob_name(&old_config));
    archive.remove(&Archive::blob_name(&runtime_id));
    runtime["config"]["digest"] = json!(archive.add_blob(text.as_bytes()));
    runtime["config"]["size"] = json!(text.len());
    let runtime_bytes = json_bytes(&runtime);
    index["manifests"][0]["digest"] = json!(archive.add_blob(&runtime_bytes));
    index["manifests"][0]["size"] = json!(runtime_bytes.len());
    archive.set("index.json", &json_bytes(&index));
    archive.bytes()
}

fn seal_config(label: &str, tail: &str) -> Result<(), String> {
    let bytes = with_config_tail(tail);
    Rig::new(label)
        .seal(&Job::new(&bytes).revision(REVISION))
        .result
        .map(drop)
}

#[test]
fn a_config_with_an_unrelated_extra_key_is_still_sealed() {
    assert_eq!(
        seal_config("folded-control", r#""extra":{"a":1,"b":2}"#),
        Ok(())
    );
}

#[test]
fn a_config_key_that_repeats_a_field_in_another_case_is_refused() {
    let rows = [
        (
            "an upper-case Architecture after architecture",
            r#""Architecture":"arm64""#.to_owned(),
        ),
        (
            "a Config object with other labels after config",
            format!(
                r#""Config":{{"Labels":{{"org.opencontainers.image.revision":"{OTHER_REVISION}"}}}}"#
            ),
        ),
    ];
    for (label, tail) in rows {
        assert_eq!(
            seal_config("folded-config", &tail),
            Err(FOLDED.to_owned()),
            "{label}"
        );
    }
}

fn seal_subject(label: &str, extra: &str) -> Result<(), String> {
    let built = Model::real().build();
    let mut archive = built.archive.clone();
    let att_id = built.attestation.clone();
    let raw = String::from_utf8(archive.blob(&att_id)).unwrap_or_else(|e| unreachable!("{e}"));
    let at = raw
        .find("\"subject\":{")
        .unwrap_or_else(|| unreachable!("a subject"));
    let close = at
        + raw[at..]
            .find('}')
            .unwrap_or_else(|| unreachable!("a closing brace"));
    let patched = format!("{},{extra}{}", &raw[..close], &raw[close..]);
    archive.remove(&Archive::blob_name(&att_id));
    let new_att = archive.add_blob(patched.as_bytes());
    let mut index: Value =
        serde_json::from_slice(&archive.get("index.json")).unwrap_or_else(|e| unreachable!("{e}"));
    let root_id = index["manifests"][0]["digest"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let mut root: Value =
        serde_json::from_slice(&archive.blob(&root_id)).unwrap_or_else(|e| unreachable!("{e}"));
    archive.remove(&Archive::blob_name(&root_id));
    root["manifests"][1]["digest"] = json!(new_att);
    root["manifests"][1]["size"] = json!(patched.len());
    let root_bytes = json_bytes(&root);
    index["manifests"][0]["digest"] = json!(archive.add_blob(&root_bytes));
    index["manifests"][0]["size"] = json!(root_bytes.len());
    archive.set("index.json", &json_bytes(&index));
    Rig::new(label)
        .seal(&Job::new(&archive.bytes()).attested())
        .result
        .map(drop)
}

#[test]
fn an_attestation_subject_with_an_unrelated_extra_key_is_still_sealed() {
    assert_eq!(
        seal_subject("folded-subject-control", r#""extra":1"#),
        Ok(())
    );
}

#[test]
fn an_attestation_subject_key_that_repeats_a_field_in_another_case_is_refused() {
    let other = format!("sha256:{}", "f".repeat(64));
    let rows = [("a second Digest", format!(r#""Digest":"{other}""#))];
    for (label, extra) in rows {
        assert_eq!(
            seal_subject("folded-subject", &extra),
            Err(FOLDED.to_owned()),
            "{label}"
        );
    }
}

#[test]
fn a_config_key_with_a_non_ascii_character_is_refused() {
    for escape in NON_ASCII_ESCAPES {
        for (place, tail) in [
            ("top level", format!(r#""x{escape}":1"#)),
            (
                "nested label map",
                format!(r#""extra":{{"Labels":{{}},"{escape}":{{}}}}"#),
            ),
        ] {
            assert_eq!(
                seal_config("non-ascii-config", &tail),
                Err(NON_ASCII.to_owned()),
                "{escape} at {place}"
            );
        }
    }
}

#[test]
fn an_attestation_subject_key_with_a_non_ascii_character_is_refused() {
    for escape in NON_ASCII_ESCAPES {
        assert_eq!(
            seal_subject("non-ascii-subject", &format!(r#""{escape}ize":1"#)),
            Err(NON_ASCII.to_owned()),
            "{escape}"
        );
    }
}
