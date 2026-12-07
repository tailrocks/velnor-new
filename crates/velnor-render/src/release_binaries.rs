// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, PrivateSources};
use velnor_release::{
    BinaryFormat, BinaryPlan, BuildPath, BuildTools, ReleasePlan, ReleaseRunners, ReleaseTarget,
};

use crate::private_handoff::consumer_steps;
use crate::private_steps::{anonymous_fetch, release_phase as private_phase};
use crate::release::{FROM_A_PUSH, GATE_IS_READY};
use crate::release_assets::{
    STAGE_SHELL, archive_packaging, asset, bind_version, read_version, selection, uploaded,
    versioned,
};
use crate::release_attest::verify;
use crate::release_context::{BuildContext, Private, package_tag, private_mbx_store};
use crate::release_macho::macho_steps;
use crate::release_outputs::commit_output;
use crate::release_raw::{raw_packaging, smoke_steps};
use crate::release_source::PUSHED_COMMIT;
use crate::release_steps::{checkout, expression, join, permissions, shell_word, variables};
use crate::release_tools::{cargo, exec, isolation_env, tool_steps};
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
    tools: &BuildTools,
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
                        tools,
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
            "{GATE_IS_READY} && {FROM_A_PUSH} && needs.tag.outputs.{} != ''",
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
    tools: &BuildTools,
    runners: ReleaseRunners,
) -> RenderedJob {
    let runner = binary.runner(platform, runners);
    RenderedJob {
        permissions: build_permissions(private),
        env: isolation_env(),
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
                tools,
                runner,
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
        tools,
        runner,
    } = context;
    let triple = platform.triple(binary.libc);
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
    let requests = tools.build_requests(zigbuild, runner);
    let packaging = packaging_steps(
        binary,
        platform,
        &release_dir,
        tag,
        helper,
        private.is_some(),
        &exec(&requests, "rustc --version"),
    );
    let mut steps = vec![RenderedStep {
        id: Some("source".to_owned()),
        ..checkout(source, 1)
    }];
    if mbx {
        steps.push(private_mbx_store(&build_id(&binary.package, platform)));
    }
    steps.push(same_commit);
    if let Some(private) = private.as_ref() {
        steps.extend(private_steps(binary, platform, private));
    }
    steps.extend(tool_steps(tools, zigbuild, runner));
    let mut target_step = command(
        format!("Add the {triple} target"),
        exec(&requests, &format!("rustup target add {triple}")),
    );
    target_step.env = vec![(
        "RUSTUP_TOOLCHAIN".to_owned(),
        Value::Text("stable".to_owned()),
    )];
    steps.push(target_step);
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
                    "{} {profile_flag} --locked{offline} --manifest-path Cargo.toml{} --target {triple} --target-dir target",
                    cargo(tools, zigbuild, runner),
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
    rustc: &str,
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
            let triple = platform.triple(binary.libc);
            steps.extend(raw_packaging(
                binary,
                platform,
                triple,
                release_dir,
                tag,
                rustc,
            ));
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

fn private_steps(
    binary: &BinaryPlan,
    platform: ReleaseTarget,
    private: &Private<'_>,
) -> Vec<RenderedStep> {
    let manifest = join(&binary.root, "Cargo.toml");
    let mut steps = vec![install_helper(private.helper)];
    match private.sources.handoff() {
        Some(handoff) => steps.extend(consumer_steps(
            &build_id(&binary.package, platform),
            handoff.signing_public_key,
            anonymous_fetch(&manifest),
            None,
        )),
        None => steps.extend(private_phase(private.sources, &manifest)),
    }
    steps
}

pub(crate) fn build_permissions(private: Option<&PrivateSources>) -> Vec<(String, String)> {
    let handoff = private.is_some_and(|sources| sources.handoff().is_some());
    let scopes: &[(&str, &str)] = if handoff {
        &[("actions", "read"), ("contents", "read")]
    } else {
        &[("contents", "read")]
    };
    permissions(scopes)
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
