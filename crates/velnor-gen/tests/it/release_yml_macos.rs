// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::release_family_fixture::generate;
use crate::release_fixture::{APP, render, steps, uses};
use crate::release_yml_binaries::{job, runs};
use crate::yaml_tree::Node;

type TestResult = Result<(), Box<dyn Error>>;

const SETUP: &str = "/setup-velnor@";
const RELEASE_DIR: &str = "target/{triple}/release";

struct Case {
    triple: &'static str,
    arch: &'static str,
    platform: &'static str,
}

const ARM64: Case = Case {
    triple: "aarch64-apple-darwin",
    arch: "arm64",
    platform: "macos-arm64",
};
const X64: Case = Case {
    triple: "x86_64-apple-darwin",
    arch: "x86_64",
    platform: "macos-x64",
};

fn archive_config(native: bool, smoke: bool) -> String {
    format!(
        "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\nplatforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\nmacos_deployment_target = \"12.0\"\nchecksum_files = \"sha256\"\nmacos_runner = {native}\nsmoke = {smoke}\n"
    )
}

fn raw_config(native: bool, smoke: bool, extra: &str) -> String {
    format!(
        "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\nformat = \"raw\"\nplatforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\nmacos_deployment_target = \"12.0\"\nmacos_runner = {native}\nsmoke = {smoke}\n{extra}"
    )
}

fn build<'a>(tree: &'a Node, case: &Case) -> Result<&'a Node, Box<dyn Error>> {
    job(tree, &format!("build-app-{}", case.platform))
}

fn position(job: &Node, wanted: impl Fn(&Node) -> bool) -> Option<usize> {
    steps(job).iter().position(wanted)
}

fn run_of(step: &Node) -> &str {
    step.get("run").and_then(Node::text).unwrap_or("")
}

fn helper_installs(job: &Node) -> Vec<usize> {
    steps(job)
        .iter()
        .enumerate()
        .filter(|(_, step)| uses(step).is_some_and(|action| action.contains(SETUP)))
        .map(|(index, _)| index)
        .collect()
}

fn macho_steps(job: &Node) -> Vec<(usize, &Node)> {
    steps(job)
        .iter()
        .enumerate()
        .filter(|(_, step)| run_of(step).contains("release check-macho"))
        .collect()
}

fn env_of<'a>(job: &'a Node, name: &str) -> Option<&'a str> {
    steps(job)
        .iter()
        .find(|step| run_of(step).starts_with("cargo "))
        .and_then(|step| step.at(&["env", name]))
        .and_then(Node::text)
}

fn executes_natively(job: &Node, executable: &str) -> bool {
    runs(job)
        .iter()
        .any(|run| run.starts_with(executable) && !run.contains("check-macho"))
}

#[test]
fn a_default_macos_archive_builds_on_ubuntu_with_zigbuild_checks_the_macho_and_runs_nothing()
-> TestResult {
    for smoke in [false, true] {
        let (_, tree) = render(&[APP], Some(&archive_config(false, smoke)))?;
        for case in [&ARM64, &X64] {
            let id = case.platform;
            let build = build(&tree, case)?;
            assert_eq!(
                build.get("runs-on").and_then(Node::text),
                Some("ubuntu-24.04"),
                "{id}"
            );
            let release_dir = RELEASE_DIR.replace("{triple}", case.triple);
            let commands = runs(build);
            assert!(
                commands.contains(&format!(
                    "cargo zigbuild --release --locked --manifest-path Cargo.toml --package app --bin rg --target {} --target-dir target",
                    case.triple
                ).as_str()),
                "{id}: {commands:?}"
            );
            assert_eq!(env_of(build, "MACOSX_DEPLOYMENT_TARGET"), Some("12.0"), "{id}");
            let checks = macho_steps(build);
            assert_eq!(checks.len(), 1, "{id}");
            assert_eq!(
                run_of(checks[0].1),
                format!(
                    "velnor-ci release check-macho {release_dir}/rg --arch={} --deployment-target=12.0",
                    case.arch
                ),
                "{id}"
            );
            assert!(checks[0].1.get("id").is_none() && checks[0].1.get("if").is_none());
            let installs = helper_installs(build);
            assert_eq!(installs.len(), 1, "{id}");
            assert!(installs[0] < checks[0].0, "{id}");
            assert!(!executes_natively(build, &format!("{release_dir}/rg")), "{id}");
            assert!(!commands.iter().any(|run| run.contains("check-tag")), "{id}");
            let pack = format!(
                "tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner -czf rg-{}.tar.gz -C {release_dir} rg",
                case.triple
            );
            assert!(commands.contains(&pack.as_str()), "{id}: {commands:?}");
            let packed = position(build, |step| run_of(step) == pack).ok_or("no pack")?;
            assert!(checks[0].0 < packed, "{id}");
            assert!(
                commands.contains(
                    &format!(
                        "sha256sum rg-{0}.tar.gz > rg-{0}.tar.gz.sha256",
                        case.triple
                    )
                    .as_str()
                ),
                "{id}: {commands:?}"
            );
            assert!(!commands.iter().any(|run| run.contains("shasum")), "{id}");
        }
    }
    Ok(())
}

#[test]
fn a_native_macos_archive_builds_on_macos_15_packs_with_the_macos_tools_and_guards_the_run()
-> TestResult {
    for smoke in [false, true] {
        let (_, tree) = render(&[APP], Some(&archive_config(true, smoke)))?;
        for case in [&ARM64, &X64] {
            let id = case.platform;
            let build = build(&tree, case)?;
            assert_eq!(build.get("runs-on").and_then(Node::text), Some("macos-15"), "{id}");
            let release_dir = RELEASE_DIR.replace("{triple}", case.triple);
            let commands = runs(build);
            assert!(
                commands.contains(&format!(
                    "cargo build --release --locked --manifest-path Cargo.toml --package app --bin rg --target {} --target-dir target",
                    case.triple
                ).as_str()),
                "{id}: {commands:?}"
            );
            assert_eq!(env_of(build, "MACOSX_DEPLOYMENT_TARGET"), Some("12.0"), "{id}");
            let checks = macho_steps(build);
            assert_eq!(checks.len(), 1, "{id}");
            let arm = case.arch == "arm64";
            assert_eq!(
                run_of(checks[0].1),
                format!(
                    "velnor-ci release check-macho {release_dir}/rg --arch={} --deployment-target=12.0{}",
                    case.arch,
                    if arm { " --report-host-runnable" } else { "" }
                ),
                "{id}"
            );
            assert_eq!(
                checks[0].1.get("id").and_then(Node::text),
                arm.then_some("macho"),
                "{id}"
            );
            let installs = helper_installs(build);
            assert_eq!(installs.len(), 1, "{id}");
            assert!(installs[0] < checks[0].0, "{id}");
            let version = format!("{release_dir}/rg --version");
            let tag = format!("{release_dir}/rg check-tag \"$TAG\"");
            let guard = "${{ steps.macho.outputs.host_runnable == 'true' }}";
            let guarded = |command: &str| {
                steps(build)
                    .iter()
                    .find(|step| run_of(step) == command)
                    .map(|step| step.get("if").and_then(Node::text))
            };
            if arm {
                assert_eq!(guarded(&version), Some(Some(guard)), "{id} {smoke}");
                assert_eq!(
                    guarded(&tag),
                    smoke.then_some(Some(guard)),
                    "{id} {smoke}"
                );
            } else {
                assert_eq!(guarded(&version), None, "{id}");
                assert_eq!(guarded(&tag), None, "{id}");
            }
            let run_at = position(build, |step| run_of(step) == version);
            assert!(run_at.is_none_or(|at| checks[0].0 < at), "{id}");
            assert!(
                commands.iter().any(|run| run.starts_with("COPYFILE_DISABLE=1 tar -cf ")),
                "{id}: {commands:?}"
            );
            assert!(
                commands.contains(
                    &format!(
                        "shasum -a 256 rg-{0}.tar.gz > rg-{0}.tar.gz.sha256",
                        case.triple
                    )
                    .as_str()
                ),
                "{id}: {commands:?}"
            );
            assert!(!commands.iter().any(|run| run.starts_with("sha256sum")), "{id}");
            assert!(!commands.iter().any(|run| run.starts_with("tar --sort")), "{id}");
        }
    }
    Ok(())
}

#[test]
fn a_linux_job_beside_a_native_macos_entry_still_builds_with_zigbuild() -> TestResult {
    let (_, tree) = render(&[APP], Some(&archive_config(true, false)))?;
    let linux = job(&tree, "build-app-linux-x64")?;
    assert_eq!(linux.get("runs-on").and_then(Node::text), Some("ubuntu-24.04"));
    assert!(
        runs(linux)
            .iter()
            .any(|run| run.starts_with("cargo zigbuild ") && run.contains("x86_64-unknown-linux-musl"))
    );
    assert_eq!(macho_steps(linux).len(), 0);
    assert_eq!(helper_installs(linux).len(), 0);
    Ok(())
}

#[test]
fn a_raw_macos_asset_is_checked_only_with_smoke_and_before_the_upload() -> TestResult {
    let (_, unchecked) = render(&[APP], Some(&raw_config(false, false, "")))?;
    for case in [&ARM64, &X64] {
        let build = build(&unchecked, case)?;
        assert!(macho_steps(build).is_empty(), "{}", case.platform);
        assert!(helper_installs(build).is_empty(), "{}", case.platform);
    }
    let (_, tree) = render(&[APP], Some(&raw_config(false, true, "")))?;
    for case in [&ARM64, &X64] {
        let id = case.platform;
        let build = build(&tree, case)?;
        let checks = macho_steps(build);
        assert_eq!(checks.len(), 1, "{id}");
        assert_eq!(
            run_of(checks[0].1),
            format!(
                "velnor-ci release check-macho ./rg-{id} --arch={} --deployment-target=12.0",
                case.arch
            ),
            "{id}"
        );
        let copy = position(build, |step| run_of(step) == format!("cp target/{}/release/rg rg-{id}", case.triple))
            .ok_or("no copy")?;
        let upload = position(build, |step| uses(step).is_some_and(|action| action.contains("upload-artifact")))
            .ok_or("no upload")?;
        assert!(copy < checks[0].0 && checks[0].0 < upload, "{id}");
        let installs = helper_installs(build);
        assert_eq!(installs.len(), 1, "{id}");
        assert!(installs[0] < checks[0].0, "{id}");
        assert!(!executes_natively(build, &format!("./rg-{id}")), "{id}");
    }
    Ok(())
}

#[test]
fn a_versioned_raw_asset_with_an_extra_binary_is_checked_in_the_stage_folder() -> TestResult {
    let extra = "asset_name = \"{{ bin }}-{{ version }}-{{ platform }}\"\nbins = [{ bin = \"rg\" }]\n";
    let config = raw_config(false, true, extra).replace("bin = \"rg\"\nformat", "format");
    let (_, tree) = render(&[APP], Some(&config))?;
    let build = build(&tree, &ARM64)?;
    let checks = macho_steps(build);
    assert_eq!(checks.len(), 2);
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
    assert_eq!(installs.len(), 1);
    assert!(installs[0] < checks[0].0);
    assert!(!runs(build).iter().any(|run| run.ends_with(" --version") && !run.contains("rustc")));
    Ok(())
}

#[test]
fn a_native_raw_arm64_asset_runs_its_main_binary_only_after_a_host_runnable_report() -> TestResult {
    let (_, tree) = render(&[APP], Some(&raw_config(true, true, "")))?;
    let build = build(&tree, &ARM64)?;
    let checks = macho_steps(build);
    assert_eq!(checks.len(), 1);
    assert!(run_of(checks[0].1).ends_with("--deployment-target=12.0 --report-host-runnable"));
    for command in ["./rg-macos-arm64 --version", "./rg-macos-arm64 check-tag \"$TAG\""] {
        let step = steps(build)
            .iter()
            .find(|step| run_of(step) == command)
            .ok_or(command)?;
        assert_eq!(
            step.get("if").and_then(Node::text),
            Some("${{ steps.macho.outputs.host_runnable == 'true' }}")
        );
    }
    let intel = job(&tree, "build-app-macos-x64")?;
    assert!(!executes_natively(intel, "./rg-macos-x64"));
    assert!(!runs(intel).iter().any(|run| run.contains("check-tag")));
    let (_, quiet) = render(&[APP], Some(&raw_config(true, false, "")))?;
    let silent = build_of(&quiet)?;
    assert!(macho_steps(silent).is_empty() && helper_installs(silent).is_empty());
    assert!(!runs(silent).iter().any(|run| run.ends_with(" --version") && !run.contains("rustc")));
    Ok(())
}

fn build_of(tree: &Node) -> Result<&Node, Box<dyn Error>> {
    build(tree, &ARM64)
}

#[test]
fn the_individual_sums_job_has_one_unconditional_checksum_step() -> TestResult {
    let (_, tree) = render(&[APP], Some(&archive_config(false, false)))?;
    let sums = job(&tree, "sums-app")?;
    let writes: Vec<&Node> = steps(sums)
        .iter()
        .filter(|step| step.get("name").and_then(Node::text) == Some("Write SHA256SUMS"))
        .collect();
    assert_eq!(writes.len(), 1);
    assert!(writes[0].get("if").is_none());
    assert!(run_of(writes[0]).starts_with("sha256sum "));
    assert!(!runs(sums).iter().any(|run| run.contains("shasum")));
    Ok(())
}

#[test]
fn the_family_sums_job_lists_each_optional_macos_asset_once_gated_by_presence_alone()
-> TestResult {
    let config = "family_tag = \"tools-v{{ version }}\"\nroots = [\".\", \"tools\"]\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\noptional_platforms = [\"macos-arm64\", \"macos-x64\"]\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\"]\n";
    let (_, tree) = generate(&format!("0.1.{}", velnor_gen::MACHO_HELPER.2), config)?;
    let sums = job(&tree, "sums-family")?;
    let all = steps(sums);
    let writes: Vec<&Node> = all
        .iter()
        .filter(|step| step.get("name").and_then(Node::text) == Some("Write SHA256SUMS"))
        .collect();
    assert_eq!(writes.len(), 1);
    assert!(writes[0].get("if").is_none());
    assert!(run_of(writes[0]).starts_with("sha256sum "));
    for file in ["app-aarch64-apple-darwin.tar.gz", "app-x86_64-apple-darwin.tar.gz"] {
        let adds: Vec<&Node> = all
            .iter()
            .filter(|step| step.get("name").and_then(Node::text) == Some(&format!("Add {file} to SHA256SUMS")))
            .collect();
        assert_eq!(adds.len(), 1, "{file}");
        assert_eq!(
            adds[0].get("if").and_then(Node::text),
            Some(format!("${{{{ hashFiles('dist/{file}') != '' }}}}").as_str())
        );
        assert_eq!(run_of(adds[0]), format!("sha256sum {file} >> SHA256SUMS"));
    }
    assert!(!runs(sums).iter().any(|run| run.contains("shasum")));
    Ok(())
}
