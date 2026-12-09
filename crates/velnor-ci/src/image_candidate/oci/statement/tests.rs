// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::{
    Named, Predicate, Refusal, SLSA, SPDX, Statement, Subject, judge, names_runtime_manifest,
};
use crate::image_publish::pins::Revision;

const RUNTIME: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const OTHER: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn revision(letter: char) -> Revision {
    Revision::parse(&letter.to_string().repeat(40)).unwrap_or_else(|e| unreachable!("{e}"))
}

fn named(digests: &[Option<&str>]) -> Subject {
    let digests = digests
        .iter()
        .map(|digest| digest.map(str::to_owned))
        .collect();
    Named::new(digests).map_or(Subject::Unnamed, Subject::Named)
}

fn provenance(subject: Subject, commit: Option<char>) -> Statement {
    Statement {
        predicate: Predicate::Provenance,
        subject,
        source_revision: commit.map(revision),
    }
}

fn sbom(subject: Subject) -> Statement {
    Statement {
        predicate: Predicate::Sbom,
        subject,
        source_revision: None,
    }
}

#[test]
fn judge_decides_every_statement_set() {
    let runtime = || named(&[Some(RUNTIME)]);
    let cases: Vec<(&str, Vec<Statement>, Result<(), Refusal>)> = vec![
        (
            "an empty subject and the same commit is accepted (the documented limit)",
            vec![provenance(Subject::Unnamed, Some('a'))],
            Ok(()),
        ),
        (
            "an empty subject and another commit",
            vec![provenance(Subject::Unnamed, Some('b'))],
            Err(Refusal::Revision),
        ),
        (
            "an empty subject and no recorded commit",
            vec![provenance(Subject::Unnamed, None)],
            Err(Refusal::Revision),
        ),
        (
            "a subject naming the runtime and the same commit",
            vec![provenance(runtime(), Some('a'))],
            Ok(()),
        ),
        (
            "a subject naming another image",
            vec![provenance(named(&[Some(OTHER)]), Some('a'))],
            Err(Refusal::OtherImage),
        ),
        (
            "a subject that also names another image",
            vec![provenance(named(&[Some(RUNTIME), Some(OTHER)]), Some('a'))],
            Err(Refusal::OtherImage),
        ),
        (
            "a subject entry without a sha256",
            vec![provenance(named(&[None]), Some('a'))],
            Err(Refusal::OtherImage),
        ),
        (
            "an SBOM beside provenance of the same commit",
            vec![
                sbom(Subject::Unnamed),
                provenance(Subject::Unnamed, Some('a')),
            ],
            Ok(()),
        ),
        (
            "an SBOM after provenance of the same commit",
            vec![
                provenance(Subject::Unnamed, Some('a')),
                sbom(Subject::Unnamed),
            ],
            Ok(()),
        ),
        (
            "an SBOM beside provenance of another commit",
            vec![
                sbom(Subject::Unnamed),
                provenance(Subject::Unnamed, Some('b')),
            ],
            Err(Refusal::Revision),
        ),
        (
            "an SBOM with no provenance in its manifest",
            vec![sbom(Subject::Unnamed)],
            Err(Refusal::UnboundSbom),
        ),
        (
            "an SBOM naming another image",
            vec![
                sbom(named(&[Some(OTHER)])),
                provenance(Subject::Unnamed, Some('a')),
            ],
            Err(Refusal::OtherImage),
        ),
        (
            "one provenance of two for another commit",
            vec![
                provenance(Subject::Unnamed, Some('a')),
                provenance(Subject::Unnamed, Some('b')),
            ],
            Err(Refusal::Revision),
        ),
    ];
    for (label, statements, expected) in cases {
        assert_eq!(
            judge(&statements, RUNTIME, &revision('a')),
            expected,
            "{label}"
        );
    }
}

fn body(predicate_type: &str) -> Value {
    json!({
        "_type": "https://in-toto.io/Statement/v1",
        "predicateType": predicate_type,
        "subject": [],
        "predicate": {},
    })
}

fn recording(commit: &Value) -> Value {
    let mut statement = body(SLSA);
    statement["predicate"] = json!({"buildDefinition": {"externalParameters": {"request": {
        "args": {"label:org.opencontainers.image.revision": commit},
    }}}});
    statement
}

#[test]
fn parse_turns_a_statement_into_domain_types_or_refuses_it() {
    let mut other_type = body(SLSA);
    other_type["_type"] = json!("https://in-toto.io/Statement/v0.1");
    let mut no_subject = body(SLSA);
    no_subject.as_object_mut().map(|map| map.remove("subject"));
    let mut object_subject = body(SLSA);
    object_subject["subject"] = json!({"digest": {"sha256": RUNTIME}});
    let refused: Vec<(&str, Value, Predicate)> = vec![
        ("another statement type", other_type, Predicate::Provenance),
        (
            "a predicateType other than the annotation",
            body(SPDX),
            Predicate::Provenance,
        ),
        ("no subject", no_subject, Predicate::Provenance),
        (
            "a subject that is an object",
            object_subject,
            Predicate::Provenance,
        ),
    ];
    for (label, value, predicate) in refused {
        assert_eq!(
            Statement::parse(&value, predicate),
            Err(Refusal::Incorrect),
            "{label}"
        );
    }

    let parsed = Statement::parse(&body(SLSA), Predicate::Provenance);
    assert_eq!(parsed, Ok(provenance(Subject::Unnamed, None)));
    let mut with_subject = body(SPDX);
    with_subject["subject"] = json!([{"digest": {"sha256": RUNTIME}}, {"name": "x"}]);
    assert_eq!(
        Statement::parse(&with_subject, Predicate::Sbom),
        Ok(sbom(named(&[Some(RUNTIME), None])))
    );
}

#[test]
fn parse_reads_only_a_well_formed_revision() {
    let good = "a".repeat(40);
    let cases: Vec<(&str, Value, Option<char>)> = vec![
        ("a full lowercase commit", json!(good), Some('a')),
        ("a short commit", json!("aaaaaaa"), None),
        ("an uppercase commit", json!("A".repeat(40)), None),
        (
            "a commit with a trailing newline",
            json!(format!("{good}\n")),
            None,
        ),
        ("an array", json!([good]), None),
        ("null", Value::Null, None),
    ];
    for (label, commit, expected) in cases {
        let parsed = Statement::parse(&recording(&commit), Predicate::Provenance);
        assert_eq!(
            parsed,
            Ok(provenance(Subject::Unnamed, expected)),
            "{label}"
        );
    }
    let mut spdx = body(SPDX);
    spdx["predicate"] = recording(&json!(good))["predicate"].clone();
    assert_eq!(
        Statement::parse(&spdx, Predicate::Sbom),
        Ok(sbom(Subject::Unnamed))
    );
}

#[test]
fn the_manifest_subject_must_carry_the_whole_runtime_size() {
    let digest = "sha256:abc";
    let cases = [
        (
            "the runtime digest and size",
            json!({"digest": digest, "size": 476}),
            true,
        ),
        ("no size", json!({"digest": digest}), false),
        (
            "a string size",
            json!({"digest": digest, "size": "476"}),
            false,
        ),
        (
            "a fractional size",
            json!({"digest": digest, "size": 476.5}),
            false,
        ),
        (
            "a whole size written as a float",
            json!({"digest": digest, "size": 476.0}),
            false,
        ),
        (
            "a negative size",
            json!({"digest": digest, "size": -476}),
            false,
        ),
        ("another size", json!({"digest": digest, "size": 1}), false),
        (
            "another digest",
            json!({"digest": "sha256:def", "size": 476}),
            false,
        ),
        ("no digest", json!({"size": 476}), false),
        (
            "a digest that is not a string",
            json!({"digest": 7, "size": 476}),
            false,
        ),
    ];
    for (label, subject, expected) in cases {
        assert_eq!(
            names_runtime_manifest(&subject, digest, 476),
            expected,
            "{label}"
        );
    }
}
