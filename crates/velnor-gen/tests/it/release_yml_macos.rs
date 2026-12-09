// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::{MACHO_HELPER};
use std::error::Error;

use crate::release_family_fixture::generate;
use crate::release_fixture::{APP, MBX_REQUESTS, ZIGBUILD_REQUESTS, executed, render, steps, uses};
use crate::release_yml_binaries::{job, runs};
use crate::yaml_tree::Node;

type TestResult = Result<(), Box<dyn Error>>;

const SETUP: &str = "/setup-velnor@";
const RELEASE_DIR: &str = "target/{triple}/release";

pub(super) struct Case {
    pub(super) triple: &'static str,
    pub(super) arch: &'static str,
    pub(super) platform: &'static str,
}

pub(super) const ARM64: Case = Case {
    triple: "aarch64-apple-darwin",
    arch: "arm64",
    platform: "macos-arm64",
};
pub(super) const X64: Case = Case {
    triple: "x86_64-apple-darwin",
    arch: "x86_64",
    platform: "macos-x64",
};

pub(super) fn archive_config(native: bool, smoke: bool) -> String {
    format!(
        "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\nplatforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\nmacos_deployment_target = \"12.0\"\nchecksum_files = \"sha256\"\nmacos_runner = {native}\nsmoke = {smoke}\n"
    )
}

pub(super) fn raw_config(native: bool, smoke: bool, extra: &str) -> String {
    format!(
        "[[binaries]]\npackage = \"app\"\nbin = \"rg\"\nformat = \"raw\"\nplatforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\nmacos_deployment_target = \"12.0\"\nmacos_runner = {native}\nsmoke = {smoke}\n{extra}"
    )
}

pub(super) fn build<'a>(tree: &'a Node, case: &Case) -> Result<&'a Node, Box<dyn Error>> {
    job(tree, &format!("build-app-{}", case.platform))
}

pub(super) fn position(job: &Node, wanted: impl Fn(&Node) -> bool) -> Option<usize> {
    steps(job).iter().position(wanted)
}

pub(super) fn run_of(step: &Node) -> &str {
    step.get("run").and_then(Node::text).unwrap_or("")
}

pub(super) fn helper_installs(job: &Node) -> Vec<usize> {
    steps(job)
        .iter()
        .enumerate()
        .filter(|(_, step)| uses(step).is_some_and(|action| action.contains(SETUP)))
        .map(|(index, _)| index)
        .collect()
}

pub(super) fn macho_steps(job: &Node) -> Vec<(usize, &Node)> {
    steps(job)
        .iter()
        .enumerate()
        .filter(|(_, step)| run_of(step).contains("release check-macho"))
        .collect()
}

pub(super) fn env_of<'a>(job: &'a Node, name: &str) -> Option<&'a str> {
    steps(job)
        .iter()
        .find(|step| run_of(step).contains("-- cargo "))
        .and_then(|step| step.at(&["env", name]))
        .and_then(Node::text)
}

pub(super) fn executes_natively(job: &Node, executable: &str) -> bool {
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
                Some("ubuntu-26.04"),
                "{id}"
            );
            let release_dir = RELEASE_DIR.replace("{triple}", case.triple);
            let commands = runs(build);
            assert!(
                commands.contains(&executed(
                    ZIGBUILD_REQUESTS,
                    &format!(
                        "cargo zigbuild --release --locked --manifest-path Cargo.toml --package app --bin rg --target {} --target-dir target",
                        case.triple
                    ),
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
                commands.contains(&executed(
                    MBX_REQUESTS,
                    &format!(
                        "cargo build --release --locked --manifest-path Cargo.toml --package app --bin rg --target {} --target-dir target",
                        case.triple
                    ),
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
            let staged = position(build, |step| run_of(step).starts_with("mkdir -p \"$RUNNER_TEMP/pack\""))
                .ok_or("no stage step")?;
            let uploaded = position(build, |step| {
                uses(step).is_some_and(|action| action.contains("upload-artifact"))
            })
            .ok_or("no upload")?;
            assert!(
                checks[0].0 < staged && staged < uploaded,
                "{id} {smoke}: check-macho must run before the pack and the upload"
            );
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
    assert_eq!(linux.get("runs-on").and_then(Node::text), Some("ubuntu-26.04"));
    assert!(
        runs(linux)
            .iter()
            .any(|run| run.contains("-- cargo zigbuild ") && run.contains("x86_64-unknown-linux-musl"))
    );
    assert_eq!(macho_steps(linux).len(), 0);
    assert_eq!(helper_installs(linux).len(), 0);
    Ok(())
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
    let (_, tree) = generate(&format!("0.1.{}", MACHO_HELPER.patch()), config)?;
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

#[test]
fn the_default_deployment_target_is_eleven_zero_on_every_macos_build() -> TestResult {
    let (_, tree) = render(
        &[APP],
        Some("[[binaries]]\npackage = \"app\"\nplatforms = [\"macos-arm64\", \"macos-x64\"]\n"),
    )?;
    for case in [&ARM64, &X64] {
        let build = build(&tree, case)?;
        assert_eq!(env_of(build, "MACOSX_DEPLOYMENT_TARGET"), Some("11.0"), "{}", case.platform);
        assert!(
            macho_steps(build)
                .iter()
                .all(|(_, step)| run_of(step).contains("--deployment-target=11.0")),
            "{}",
            case.platform
        );
    }
    Ok(())
}
