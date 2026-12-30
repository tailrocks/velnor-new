// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn append_invocation(value: &mut Value, invocation: Value) {
    let mut invocations = value["invocations"].as_array().cloned().unwrap_or_default();
    invocations.push(invocation);
    value["invocations"] = json!(invocations);
}

#[test]
fn different_observed_profiles_are_not_reported_as_the_same_rebuild() {
    let mut first = workspace_app(
        json!([artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/debug/deps/libapp-aaaaaaaaaaaaaaaa.rmeta"]
        )]),
        None,
    );
    first["invocations"][0]["argv"] = json!(["cargo", "clippy", "--workspace", "--all-targets"]);
    first["invocations"][0]["artifacts"][0]["profile"]["test"] = json!(false);
    let mut second = workspace_app(
        json!([artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/debug/deps/libapp-bbbbbbbbbbbbbbbb.rmeta"]
        )]),
        None,
    );
    second["invocations"][0]["argv"] = json!(["cargo", "nextest", "run", "--workspace"]);
    second["invocations"][0]["artifacts"][0]["profile"]["test"] = json!(true);
    let mut value = first;
    append_invocation(&mut value, second["invocations"][0].clone());
    let findings = waste(&metrics(value));
    let roots = root_lines(&findings);
    assert_eq!(roots.len(), 2, "{findings:?}");
    assert_eq!(roots[0], roots[1], "{findings:?}");
    assert!(
        roots[0].starts_with(".: cannot verify restored-input reuse for app v1.0.0: "),
        "{findings:?}"
    );
    assert!(
        roots[0].ends_with("; the restore does not show a matching unit"),
        "{findings:?}"
    );
    assert!(
        roots[0].contains("\"test\":false") && roots[0].contains("\"test\":true"),
        "{findings:?}"
    );
    assert_eq!(findings.len(), 2, "{findings:?}");
}

#[test]
fn identical_observed_unit_rebuild_after_restore_is_reported() {
    let unit_artifact = || {
        artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/debug/deps/libapp-dddddddddddddddd.rmeta"],
        )
    };
    let mut first = workspace_app(json!([unit_artifact()]), None);
    let mut second = workspace_app(json!([unit_artifact()]), None);
    first["invocations"][0]["argv"] = json!(["cargo", "check", "-p", "app"]);
    second["invocations"][0]["argv"] = json!(["cargo", "check", "-p", "app"]);
    let mut value = first;
    append_invocation(&mut value, second["invocations"][0].clone());
    let findings = waste(&metrics(value));
    let roots = root_lines(&findings);
    assert_eq!(
        roots,
        vec![".: app v1.0.0 compiled despite usable restored inputs"; 2],
        "{findings:?}"
    );
    assert!(
        findings
            .iter()
            .any(|line| line == "app: identical observed compilation unit executed 2 times"),
        "{findings:?}"
    );
    assert_eq!(findings.len(), 3, "{findings:?}");
}

#[test]
fn empty_observed_identities_are_not_reported_as_the_same_rebuild() {
    let unit_artifact = || {
        artifact_kind(
            "path+file:///checkout/app#1.0.0",
            false,
            &["custom-build"],
            &["target/debug/build/app-aaaaaaaaaaaaaaaa/build_script_build-aaaaaaaaaaaaaaaa"],
        )
    };
    let mut first = workspace_app(json!([unit_artifact()]), None);
    let mut second = workspace_app(json!([unit_artifact()]), None);
    first["invocations"][0]["argv"] = json!(["cargo", "check", "-p", "app"]);
    second["invocations"][0]["argv"] = json!(["cargo", "check", "-p", "app"]);
    let mut value = first;
    append_invocation(&mut value, second["invocations"][0].clone());
    let findings = waste(&metrics(value));
    let roots = root_lines(&findings);
    assert_eq!(roots.len(), 2, "{findings:?}");
    for root in roots {
        assert_eq!(
            root,
            ".: cannot verify restored-input reuse for app v1.0.0: no unit identity recorded; the restore does not show a matching unit",
            "{findings:?}"
        );
    }
    assert_eq!(findings.len(), 2, "{findings:?}");
}
