// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn pruned_doc_and_executable_outputs_are_not_workspace_waste() {
    let mut value = lane();
    value["invocations"][0]["compilations"][0]["package"] = json!("app");
    value["invocations"][0]["compilations"][0]["workspace"] = json!(true);
    value["invocations"][0]["compilations"][0]["unchanged"] = json!(true);
    value["invocations"][0]["artifacts"] = json!([
        artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/doc/app/index.html"]
        ),
        artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/debug/app"]
        ),
        artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/debug/build/app/aaaaaaaaaaaaaaaa/out/app-aaaaaaaaaaaaaaaa"]
        ),
        artifact(
            "path+file:///checkout/app#1.0.0",
            true,
            &["target/debug/deps/libapp-bbbbbbbbbbbbbbbb.rlib"]
        ),
    ]);
    assert_eq!(waste(&metrics(value)), [] as [&str; 0]);

    let mut value = lane();
    value["invocations"][0]["compilations"][0]["package"] = json!("app");
    value["invocations"][0]["compilations"][0]["workspace"] = json!(true);
    value["invocations"][0]["compilations"][0]["unchanged"] = json!(true);
    value["invocations"][0]["artifacts"] = json!([
        artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/doc/app/index.html"]
        ),
        artifact(
            "path+file:///checkout/app#1.0.0",
            false,
            &["target/debug/deps/libapp-aaaaaaaaaaaaaaaa.rlib"]
        ),
    ]);
    assert_eq!(
        waste(&metrics(value)),
        [".: app v1.0.0 compiled despite usable restored inputs"]
    );
}

#[test]
fn normalized_root_package_keeps_pruned_outputs_distinct_from_retained_units() {
    use std::path::Path;
    use velnor_ci::observed_units::normalize;

    let checkout = Path::new("/checkout/app");
    let target = checkout.join("target");
    let package_id = "path+file:///checkout/app#1.0.0";
    let doc = artifact(package_id, false, &["target/doc/app/index.html"]);
    let executable = artifact(package_id, false, &["target/debug/app"]);
    let retained = [
        artifact(
            package_id,
            false,
            &["target/debug/deps/libapp-aaaaaaaaaaaaaaaa.rmeta"],
        ),
        artifact(
            package_id,
            false,
            &["target/debug/deps/libapp-bbbbbbbbbbbbbbbb.rlib"],
        ),
        artifact_kind(
            package_id,
            false,
            &["custom-build"],
            &["target/debug/build/app-aaaaaaaaaaaaaaaa/build_script_build-aaaaaaaaaaaaaaaa"],
        ),
    ];
    for (artifacts, expected) in [
        (json!([doc]), false),
        (json!([executable]), false),
        (json!([doc, executable, retained[0]]), true),
        (json!([doc, executable, retained[1]]), true),
        (json!([doc, executable, retained[2]]), true),
    ] {
        let mut metrics = metrics(workspace_app(artifacts, None));
        normalize(&mut metrics.invocations[0], checkout, &target);
        let violations = waste(&metrics);
        if expected {
            assert_eq!(
                violations,
                [".: app v1.0.0 compiled despite usable restored inputs"]
            );
        } else {
            assert!(violations.is_empty(), "{violations:?}");
        }
        assert!(
            metrics.invocations[0]
                .artifacts
                .iter()
                .all(|artifact| artifact.package_id == "path+file://checkout#app@1.0.0")
        );
    }
}

#[test]
fn pruned_output_classification_keeps_real_library_rebuilds() {
    let waste_line = [".: app v1.0.0 compiled despite usable restored inputs"];
    let under_doc_checkout = workspace_app(
        json!([artifact(
            "path+file:///srv/doc/project/app#1.0.0",
            false,
            &["/srv/doc/project/target/debug/deps/libapp-aaaaaaaaaaaaaaaa.rlib"]
        )]),
        Some("/srv/doc/project/target"),
    );
    assert_eq!(waste(&metrics(under_doc_checkout)), waste_line);

    let windows_doc = workspace_app(
        json!([artifact(
            "path+file:///D:/a/repo/app#1.0.0",
            false,
            &["D:\\a\\repo\\target\\doc\\app\\index.html"]
        )]),
        Some("D:\\a\\repo\\target"),
    );
    assert_eq!(waste(&metrics(windows_doc)), [] as [&str; 0]);

    let build_script = workspace_app(
        json!([artifact_kind(
            "path+file:///checkout/app#1.0.0",
            false,
            &["custom-build"],
            &["target/debug/build/app-aaaaaaaaaaaaaaaa/build_script_build-aaaaaaaaaaaaaaaa"]
        )]),
        None,
    );
    assert_eq!(waste(&metrics(build_script)), waste_line);

    let same_name = workspace_app(
        json!([
            artifact(
                "path+file:///checkout/app#1.0.0",
                false,
                &["target/debug/app"]
            ),
            artifact(
                "registry+https://github.com/rust-lang/crates.io-index#app@1.0.0",
                false,
                &["target/debug/deps/libapp-aaaaaaaaaaaaaaaa.rlib"]
            )
        ]),
        None,
    );
    assert_eq!(waste(&metrics(same_name)), [] as [&str; 0]);
}
