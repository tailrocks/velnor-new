// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::release_fixture::{APP, render, steps, uses};
use crate::release_yml_binaries::release_yml_macos::{
    ARM64, X64, build, executes_natively, helper_installs, macho_steps, position, raw_config,
    run_of,
};
use crate::release_yml_binaries::{job, runs};
use crate::yaml_tree::Node;

type TestResult = Result<(), Box<dyn Error>>;

fn upload(job: &Node) -> Result<usize, Box<dyn Error>> {
    position(job, |step| {
        uses(step).is_some_and(|action| action.contains("upload-artifact"))
    })
    .ok_or_else(|| "no upload".into())
}

fn runs_version(job: &Node) -> bool {
    runs(job)
        .iter()
        .any(|run| run.ends_with(" --version") && !run.contains("rustc"))
}

#[test]
fn a_raw_macos_asset_is_checked_before_the_upload_whatever_smoke_says() -> TestResult {
    for smoke in [false, true] {
        let (_, tree) = render(&[APP], Some(&raw_config(false, smoke, "")))?;
        for case in [&ARM64, &X64] {
            let id = case.platform;
            let build = build(&tree, case)?;
            let checks = macho_steps(build);
            assert_eq!(checks.len(), 1, "{id} {smoke}");
            assert_eq!(
                run_of(checks[0].1),
                format!(
                    "velnor-ci release check-macho ./rg-{id} --arch={} --deployment-target=12.0",
                    case.arch
                ),
                "{id} {smoke}"
            );
            let copy = position(build, |step| {
                run_of(step) == format!("cp target/{}/release/rg rg-{id}", case.triple)
            })
            .ok_or("no copy")?;
            assert!(copy < checks[0].0 && checks[0].0 < upload(build)?, "{id} {smoke}");
            let installs = helper_installs(build);
            assert_eq!(installs.len(), 1, "{id} {smoke}");
            assert!(installs[0] < checks[0].0, "{id} {smoke}");
            assert!(!executes_natively(build, &format!("./rg-{id}")), "{id} {smoke}");
        }
    }
    Ok(())
}

#[test]
fn a_versioned_raw_asset_with_an_extra_binary_is_checked_in_the_stage_folder() -> TestResult {
    let extra = "asset_name = \"{{ bin }}-{{ version }}-{{ platform }}\"\nbins = [{ bin = \"rg\" }]\n";
    for smoke in [false, true] {
        let config = raw_config(false, smoke, extra).replace("bin = \"rg\"\nformat", "format");
        let (_, tree) = render(&[APP], Some(&config))?;
        let build = build(&tree, &ARM64)?;
        let checks = macho_steps(build);
        assert_eq!(checks.len(), 2, "{smoke}");
        for (check, name) in checks.iter().zip(["app", "rg"]) {
            assert_eq!(
                run_of(check.1),
                format!(
                    "velnor-ci release check-macho \"./{name}-${{VERSION}}-macos-arm64\" --arch=arm64 --deployment-target=12.0"
                )
            );
            assert_eq!(
                check.1.get("working-directory").and_then(Node::text),
                Some("${{ runner.temp }}/stage")
            );
            assert_eq!(
                check.1.at(&["env", "VERSION"]).and_then(Node::text),
                Some("${{ steps.version.outputs.version }}")
            );
        }
        let installs = helper_installs(build);
        assert_eq!(installs.len(), 1, "{smoke}");
        assert!(installs[0] < checks[0].0, "{smoke}");
        assert!(checks[1].0 < upload(build)?, "{smoke}");
        assert!(!runs_version(build), "{smoke}");
    }
    Ok(())
}

#[test]
fn a_native_raw_arm64_asset_is_checked_before_the_upload_and_runs_only_after_a_host_report()
-> TestResult {
    for smoke in [false, true] {
        let (_, tree) = render(&[APP], Some(&raw_config(true, smoke, "")))?;
        let build = build(&tree, &ARM64)?;
        let checks = macho_steps(build);
        assert_eq!(checks.len(), 1, "{smoke}");
        assert!(
            run_of(checks[0].1).ends_with("--deployment-target=12.0 --report-host-runnable"),
            "{smoke}"
        );
        let copy = position(build, |step| {
            run_of(step) == "cp target/aarch64-apple-darwin/release/rg rg-macos-arm64"
        })
        .ok_or("no copy")?;
        assert!(copy < checks[0].0 && checks[0].0 < upload(build)?, "{smoke}");
        let installs = helper_installs(build);
        assert_eq!(installs.len(), 1, "{smoke}");
        assert!(installs[0] < checks[0].0, "{smoke}");
        let guard = Some("${{ steps.macho.outputs.host_runnable == 'true' }}");
        let command = |text: &str| {
            steps(build)
                .iter()
                .position(|step| run_of(step) == text)
                .map(|at| (at, steps(build)[at].get("if").and_then(Node::text)))
        };
        let version = command("./rg-macos-arm64 --version");
        let tag = command("./rg-macos-arm64 check-tag \"$TAG\"");
        if smoke {
            let (at, condition) = version.ok_or("no --version")?;
            assert!(checks[0].0 < at);
            assert_eq!(condition, guard);
            let (at, condition) = tag.ok_or("no check-tag")?;
            assert!(checks[0].0 < at);
            assert_eq!(condition, guard);
        } else {
            assert_eq!(version, None);
            assert_eq!(tag, None);
        }
        let intel = job(&tree, "build-app-macos-x64")?;
        assert_eq!(macho_steps(intel).len(), 1, "{smoke}");
        assert!(!executes_natively(intel, "./rg-macos-x64"), "{smoke}");
        assert!(!runs(intel).iter().any(|run| run.contains("check-tag")), "{smoke}");
    }
    Ok(())
}
