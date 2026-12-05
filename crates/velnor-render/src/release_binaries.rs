// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, PrivateSources, TokenMint};
use velnor_release::{
    BinaryFormat, BinaryPlan, BuildPath, ReleasePlan, ReleaseRunners, ReleaseTarget, ZigbuildTools,
};

use crate::install_steps::install_tools;
use crate::private_steps::{release_mint, release_phase as private_phase};
use crate::release::{FROM_A_PASSED_PUSH, GATE_IS_READY};
use crate::release_assets::{
    STAGE_SHELL, archive_packaging, asset, bind_version, read_version, selection, uploaded,
    versioned,
};
use crate::release_attest::verify;
use crate::release_context::{
    BuildContext, Private, install_zigbuild_tools, package_tag, private_mbx_store,
    zigbuild_requests,
};
use crate::release_macho::macho_steps;
use crate::release_outputs::commit_output;
use crate::release_raw::{raw_packaging, smoke_steps};
use crate::release_source::PUSHED_COMMIT;
use crate::release_steps::{
    checkout, expression, install_tool, join, permissions, shell_word, variables,
};
use crate::rules::{RenderedJob, RenderedStep, Value};
use crate::steps::install_helper;

mod publish;
use publish::{publish, sums};

const UPLOAD_ARTIFACT: &str = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";
const UPLOAD_VERSION: &str = "v7.0.2";
const DOWNLOAD_ARTIFACT: &str =
    "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333";
const DOWNLOAD_VERSION: &str = "v8.0.2";
pub(crate) const BUILD_TIMEOUT_MINUTES: u16 = 60;
pub(crate) const PUBLISH_TIMEOUT_MINUTES: u16 = 10;
pub(crate) const DIST: &str = "dist";
pub(crate) const SUMS_FILE: &str = "SHA256SUMS";

pub(crate) fn binary_jobs(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    private: Option<&PrivateSources>,
) -> Vec<RenderedJob> {
    plan.binaries
        .iter()
        .flat_map(|binary| {
            let mut jobs: Vec<RenderedJob> = binary
                .platforms
                .iter()
                .map(|platform| {
                    build(
                        binary,
                        *platform,
                        helper,
                        private,
                        plan.mbx,
                        plan.zigbuild_tools.as_ref(),
                        plan.runners,
                    )
                })
                .collect();
            jobs.push(sums(binary, plan.runners));
            if binary.attest {
                jobs.push(verify(binary, plan.runners));
            }
            jobs.push(publish(plan, binary, helper));
            jobs
        })
        .collect()
}

pub(crate) fn runner_of(
    platform: ReleaseTarget,
    binary: &BinaryPlan,
    runners: ReleaseRunners,
) -> &'static str {
    binary.runner(platform, runners)
}

pub(crate) fn triple_of(platform: ReleaseTarget, binary: &BinaryPlan) -> &'static str {
    platform.triple(binary.libc)
}

pub(crate) fn artifact(binary: &BinaryPlan, platform: ReleaseTarget) -> String {
    artifact_name(&binary.package, platform)
}

pub(crate) fn artifact_name(package: &str, platform: ReleaseTarget) -> String {
    format!("{package}-{}", platform.file_suffix())
}

pub(crate) fn build_id(package: &str, platform: ReleaseTarget) -> String {
    format!("build-{package}-{}", platform.file_suffix())
}

pub(crate) fn behind_the_gate(id: String, binary: &BinaryPlan, needs: Vec<String>) -> RenderedJob {
    let mut all = vec!["gate".to_owned(), "tag".to_owned()];
    all.extend(needs);
    RenderedJob {
        id,
        needs: all,
        condition: Some(expression(&format!(
            "{GATE_IS_READY} && {FROM_A_PASSED_PUSH} && needs.tag.outputs.{} != ''",
            binary.package
        ))),
        ..RenderedJob::default()
    }
}

fn build(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    helper: &HelperRelease,
    private: Option<&PrivateSources>,
    mbx: bool,
    zigbuild_tools: Option<&ZigbuildTools>,
    runners: ReleaseRunners,
) -> RenderedJob {
    let runner = runner_of(platform, binary, runners);
    RenderedJob {
        permissions: permissions(&[("contents", "read")]),
        runs_on: runner.to_owned(),
        timeout_minutes: BUILD_TIMEOUT_MINUTES,
        steps: build_steps(
            binary,
            platform,
            BuildContext {
                source: &tagged_source(binary),
                same_commit: same_commit(binary),
                tag: &package_tag(binary),
                private: private.map(|sources| Private { helper, sources }),
                helper,
                mbx,
                zigbuild_tools,
            },
        ),
        ..behind_the_gate(build_id(&binary.package, platform), binary, Vec::new())
    }
}

pub(crate) fn build_steps(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    context: BuildContext<'_>,
) -> Vec<RenderedStep> {
    let BuildContext {
        source,
        same_commit,
        tag,
        private,
        helper,
        mbx,
        zigbuild_tools,
    } = context;
    let triple = triple_of(platform, binary);
    let suffix = platform.file_suffix();
    let profile = binary.profile.as_deref();
    let release_dir = shell_word(&format!(
        "{}/{triple}/{}",
        join(&binary.root, "target"),
        profile.unwrap_or("release")
    ));
    let profile_flag = profile.map_or_else(
        || "--release".to_owned(),
        |name| format!("--profile {name}"),
    );
    let zigbuild = binary.build_path(platform) == BuildPath::Zigbuild;
    let packaging = packaging_steps(
        binary,
        platform,
        &release_dir,
        tag,
        helper,
        private.is_some(),
    );
    let mut steps = vec![RenderedStep {
        id: Some("source".to_owned()),
        ..checkout(source, 1)
    }];
    if mbx {
        steps.push(private_mbx_store(&build_id(&binary.package, platform)));
    }
    steps.push(same_commit);
    let minted = private
        .as_ref()
        .is_some_and(|private| release_mint(private.helper) == TokenMint::Helper);
    if let Some(private) = private.as_ref().filter(|_| minted) {
        steps.extend(private_steps(binary, private));
    }
    steps.push(if mbx || zigbuild {
        install_tools(None)
    } else {
        install_tool("rust")
    });
    let selected = zigbuild_tools.filter(|_| zigbuild).map(zigbuild_requests);
    if let Some(requests) = &selected {
        steps.push(install_zigbuild_tools(requests));
    }
    let cargo = match (&selected, zigbuild) {
        (Some(requests), _) => format!("mise exec {requests} -- cargo zigbuild"),
        (None, true) => "cargo zigbuild".to_owned(),
        (None, false) => "cargo build".to_owned(),
    };
    steps.push(command(
        format!("Add the {triple} target"),
        format!("rustup target add {triple}"),
    ));
    if let Some(private) = private.as_ref().filter(|_| !minted) {
        steps.extend(private_steps(binary, private));
    }
    if let Some(script) = binary
        .build_setup
        .as_deref()
        .filter(|_| platform.is_linux())
    {
        steps.push(setup_step(script));
    }
    let offline = if private.is_some() { " --offline" } else { "" };
    steps.extend([
        RenderedStep {
            working_directory: (binary.root != ".").then(|| binary.root.clone()),
            env: build_env(binary, platform),
            ..command(
                format!("Build {} for {suffix}", binary.package),
                format!(
                    "{cargo} {profile_flag} --locked{offline} --manifest-path Cargo.toml{} --target {triple} --target-dir target",
                    selection(binary)
                ),
            )
        },
    ]);
    steps.extend(read_version(binary, tag));
    if versioned(binary) {
        steps.push(command(
            "Create the stage folder".to_owned(),
            format!("mkdir \"{STAGE_SHELL}\""),
        ));
    }
    steps.extend(packaging);
    steps.push(upload(
        artifact(binary, platform),
        uploaded(binary, platform),
    ));
    bind_version(&mut steps);
    steps
}

fn setup_step(script: &str) -> RenderedStep {
    let script = if script.contains('/') {
        script.to_owned()
    } else {
        format!("./{script}")
    };
    command(
        "Install build dependencies".to_owned(),
        format!("bash {}", shell_word(&script)),
    )
}

fn packaging_steps(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    release_dir: &str,
    tag: &str,
    helper: &HelperRelease,
    helper_installed: bool,
) -> Vec<RenderedStep> {
    let mut steps = Vec::new();
    if binary.needs_macos_helper(platform) && !helper_installed {
        steps.push(install_helper(helper));
    }
    match binary.format {
        BinaryFormat::Archive => {
            steps.extend(macho_steps(binary, platform, release_dir));
            steps.extend(smoke_steps(binary, platform, release_dir, tag));
            steps.extend(archive_packaging(
                binary,
                platform,
                &asset(binary, platform),
                release_dir,
            ));
        }
        BinaryFormat::Raw => {
            let triple = triple_of(platform, binary);
            steps.extend(raw_packaging(binary, platform, triple, release_dir, tag));
            steps.extend(macho_steps(binary, platform, release_dir));
            steps.extend(smoke_steps(binary, platform, release_dir, tag));
        }
    }
    steps
}

fn build_env(binary: &BinaryPlan, platform: ReleaseTarget) -> Vec<(String, Value)> {
    let deployment = platform.is_macos().then(|| {
        (
            "MACOSX_DEPLOYMENT_TARGET".to_owned(),
            Value::Text(binary.macos_deployment_target.clone()),
        )
    });
    deployment
        .into_iter()
        .chain(variables(&[("VELNOR_COMMIT", PUSHED_COMMIT)]))
        .collect()
}

fn private_steps(binary: &BinaryPlan, private: &Private<'_>) -> Vec<RenderedStep> {
    let mut steps = vec![install_helper(private.helper)];
    steps.extend(private_phase(
        private.sources,
        &join(&binary.root, "Cargo.toml"),
        release_mint(private.helper),
    ));
    steps
}

fn tag_commit(binary: &BinaryPlan) -> String {
    format!(
        "${{{{ needs.tag.outputs.{} }}}}",
        commit_output(&binary.package)
    )
}

fn same_commit(binary: &BinaryPlan) -> RenderedStep {
    let expected = tag_commit(binary);
    let name = "Check that the tag is on the verified commit itself";
    let test = "test -n \"$COMMIT\" -a \"$CHECKED_OUT\" = \"$COMMIT\"";
    RenderedStep {
        env: variables(&[
            ("COMMIT", &expected),
            ("CHECKED_OUT", "${{ steps.source.outputs.commit }}"),
        ]),
        ..command(name.to_owned(), test.to_owned())
    }
}

fn tagged_source(binary: &BinaryPlan) -> String {
    format!("refs/tags/${{{{ needs.tag.outputs.{} }}}}", binary.package)
}

fn builds(binary: &BinaryPlan) -> Vec<String> {
    binary
        .platforms
        .iter()
        .map(|platform| build_id(&binary.package, *platform))
        .collect()
}

pub(crate) fn command(name: String, run: String) -> RenderedStep {
    RenderedStep {
        name,
        run: Some(run),
        ..RenderedStep::default()
    }
}

pub(crate) fn upload(name: String, path: String) -> RenderedStep {
    RenderedStep {
        name: format!("Upload {name}"),
        uses: Some(UPLOAD_ARTIFACT.to_owned()),
        uses_comment: Some(UPLOAD_VERSION.to_owned()),
        with: vec![
            ("name".to_owned(), Value::Text(name)),
            (
                "path".to_owned(),
                if path.contains("${{") {
                    Value::Expr(path)
                } else {
                    Value::Text(path)
                },
            ),
            (
                "if-no-files-found".to_owned(),
                Value::Text("error".to_owned()),
            ),
            ("retention-days".to_owned(), Value::Int(1)),
        ],
        ..RenderedStep::default()
    }
}

pub(crate) fn download(name: String) -> RenderedStep {
    download_to(name, DIST)
}

pub(crate) fn download_to(name: String, path: &str) -> RenderedStep {
    RenderedStep {
        name: format!("Download {name}"),
        uses: Some(DOWNLOAD_ARTIFACT.to_owned()),
        uses_comment: Some(DOWNLOAD_VERSION.to_owned()),
        with: vec![
            ("name".to_owned(), Value::Text(name)),
            ("path".to_owned(), Value::Text(path.to_owned())),
        ],
        ..RenderedStep::default()
    }
}
