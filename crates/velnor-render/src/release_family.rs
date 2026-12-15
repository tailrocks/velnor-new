// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, PrivateSources};
use velnor_release::{
    BinaryPlan, BuildTools, FamilyPlan, ReleaseCargo, ReleasePlan, ReleaseTarget,
    TAG_JOB_BASE_MINUTES, TapPlan,
};

use crate::release::{GATE_IS_READY, after_the_gate_with, newest_check, only_while_newest};
use crate::release_binaries::{BUILD_TIMEOUT_MINUTES, build_steps, download_to, upload};
use crate::release_checks::tag_needs;
use crate::release_context::{BuildContext, Private, private_mbx_store};
use crate::release_custom_assets::family_asset_build_job;
use crate::release_family_publish::{publish, sums, verify};
use crate::release_optional::is_optional;
use crate::release_source::{Source, source_of};
use crate::release_steps::{
    TOOLCHAIN, app_token, checkout, expression, join, permissions, shell_word, variables,
};
use crate::release_tap::notify_tap;
use crate::release_tools::{exec, isolation_env, tool_steps, tool_steps_after_mise};
use crate::rules::{RenderedJob, RenderedStep, Trust, Value};
use crate::steps::install_helper;

const TAG_STEP: &str = "family";
pub(crate) const VERSIONS_JOB: &str = "family-versions";
const VERSIONS_ARTIFACT: &str = "family-versions";
pub(crate) const VERSIONS_DIR: &str = "family-versions";
pub(crate) const TAG_OUTPUT: &str = "needs.family.outputs.tag";
pub(crate) const COMMIT_OUTPUT: &str = "needs.family.outputs.commit";
pub const FAMILY_CHECK_RUN: &str =
    "test -n \"$VERIFIED\" -a \"$CHECKED_OUT\" = \"$VERIFIED\" -a \"$FAMILY\" = \"$VERIFIED\"";
pub(crate) const BUILD_OUTPUT: &str = "needs.family.outputs.build == 'true'";

pub(crate) fn family_jobs(
    plan: &ReleasePlan,
    family: &FamilyPlan,
    helper: &HelperRelease,
    private: Option<&PrivateSources>,
    tools: Option<&BuildTools>,
) -> Vec<RenderedJob> {
    let source = source_of(plan);
    let mut jobs = vec![
        versions_job(plan, helper, &source, tools),
        tag_job(plan, family, helper, &source),
    ];
    if let Some(tools) = tools {
        for binary in &plan.binaries {
            for platform in &binary.platforms {
                jobs.push(build(
                    binary, *platform, helper, private, &source, plan.mbx, tools,
                ));
            }
        }
    }
    for asset in &plan.assets {
        jobs.push(family_asset_build_job(asset, &source, tools));
    }
    jobs.push(sums(plan, family, &source));
    if family.attest {
        jobs.push(verify(plan, family, helper, &source));
    }
    jobs.push(publish(plan, family, helper, &source));
    if let Some(tap) = &plan.tap {
        jobs.push(notify_tap(tap, helper, &source));
    }
    jobs
}

pub(crate) fn after_the_family(id: &str, needs: Vec<String>, source: &Source) -> RenderedJob {
    let mut all = vec!["gate".to_owned(), "family".to_owned()];
    all.extend(needs);
    RenderedJob {
        id: id.to_owned(),
        needs: all,
        condition: Some(expression(&format!(
            "{GATE_IS_READY} && {} && {BUILD_OUTPUT}",
            source.passed
        ))),
        ..RenderedJob::default()
    }
}

fn family_roots(plan: &ReleasePlan) -> Vec<&str> {
    plan.binaries
        .iter()
        .map(|binary| binary.root.as_str())
        .fold(Vec::new(), |mut seen, root| {
            if !seen.contains(&root) {
                seen.push(root);
            }
            seen
        })
}

pub(crate) fn version_files(plan: &ReleasePlan) -> Vec<String> {
    (0..family_roots(plan).len())
        .map(|index| format!("{VERSIONS_DIR}/family-{index}.json"))
        .collect()
}

pub(crate) fn metadata_steps(
    plan: &ReleasePlan,
    tools: Option<&BuildTools>,
    runner: &str,
    install_mise: bool,
) -> Vec<RenderedStep> {
    let mut steps = vec![
        RenderedStep::command(
            "Install the Rust toolchain".to_owned(),
            format!("rustup toolchain install {TOOLCHAIN} --profile minimal --no-self-update"),
            Trust::Generated,
        ),
        RenderedStep::command(
            "Make the versions folder".to_owned(),
            format!("mkdir {VERSIONS_DIR}"),
            Trust::Generated,
        ),
    ];
    let requests = tools.map_or_else(Vec::new, BuildTools::cargo_requests);
    if plan.mbx
        && let Some(tools) = tools
    {
        if install_mise {
            steps.extend(tool_steps(tools, false, runner));
        } else {
            steps.extend(tool_steps_after_mise(tools, false, runner));
        }
    }
    steps.extend(
        family_roots(plan)
            .into_iter()
            .zip(version_files(plan))
            .map(|(root, file)| RenderedStep {
                env: vec![(
                    "RUSTUP_TOOLCHAIN".to_owned(),
                    Value::Text(TOOLCHAIN.to_owned()),
                )],
                ..RenderedStep::command(
                    format!("Read the versions of the binaries of {root}"),
                    format!(
                        "{} --no-deps --locked --format-version 1 --manifest-path {} > {file}",
                        cargo_metadata(plan.mbx, &requests),
                        shell_word(&join(root, "Cargo.toml"))
                    ),
                    Trust::Configured,
                )
            }),
    );
    steps
}

fn versions_job(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    source: &Source,
    tools: Option<&BuildTools>,
) -> RenderedJob {
    let mut steps = vec![checkout(source.verified, 1)];
    if plan.mbx {
        steps.push(private_mbx_store(VERSIONS_JOB));
    }
    steps.push(install_helper(helper));
    if !source.tag_push {
        steps.push(newest_check());
    }
    steps.extend(metadata_steps(plan, tools, source.runners.hosted(), true));
    steps.push(upload(
        VERSIONS_ARTIFACT.to_owned(),
        VERSIONS_DIR.to_owned(),
    ));
    if !source.tag_push {
        only_while_newest(&mut steps);
    }
    RenderedJob {
        permissions: permissions(&[("contents", "read")]),
        timeout_minutes: TAG_JOB_BASE_MINUTES,
        steps,
        env: if plan.mbx {
            isolation_env()
        } else {
            Vec::new()
        },
        environment: None,
        ..after_the_gate_with(VERSIONS_JOB, source.passed, source.runners)
    }
}

fn cargo_metadata(mbx: bool, requests: &[&str]) -> String {
    let command = format!("cargo {}", ReleaseCargo::Metadata.subcommand());
    if mbx {
        exec(requests, &command)
    } else {
        command
    }
}

fn tag_job(
    plan: &ReleasePlan,
    family: &FamilyPlan,
    helper: &HelperRelease,
    source: &Source,
) -> RenderedJob {
    let files = version_files(plan);
    let mut steps = vec![install_helper(helper)];
    if !source.tag_push {
        steps.push(newest_check());
    }
    steps.extend([
        download_to(VERSIONS_ARTIFACT.to_owned(), VERSIONS_DIR),
        app_token(&[("contents", "write")]),
    ]);
    let mut env = variables(&[
        ("GITHUB_TOKEN", "${{ steps.app.outputs.token }}"),
        ("REPOSITORY", "${{ github.repository }}"),
        ("COMMIT", source.verified),
    ]);
    let mut pushed = "";
    if source.tag_push {
        env.extend(variables(&[("PUSHED_TAG", "${{ github.ref_name }}")]));
        pushed = " --pushed-tag=\"$PUSHED_TAG\"";
    }
    let mut stable = String::new();
    if let Some(tap) = &plan.tap {
        if tap.formulas.is_empty() {
            stable.push_str(" --require-stable-version --tap-casks-only");
        } else {
            stable.push_str(" --require-stable-version");
            env.push((
                "VELNOR_TAP_LINUX_X64_ASSETS".to_owned(),
                Value::Text(tap_linux_x64_assets(plan, tap)),
            ));
        }
    }
    let packages: Vec<String> = plan
        .binaries
        .iter()
        .map(|binary| format!("--package={}", shell_word(&binary.package)))
        .collect();
    steps.push(RenderedStep {
        id: Some(TAG_STEP.to_owned()),
        name: "Bind the family tag to the verified commit and open its draft release".to_owned(),
        env,
        run: Some(format!(
            "velnor-ci release family-tag --repo=\"$REPOSITORY\" --verified-commit=\"$COMMIT\"{pushed}{stable} --tag-pattern={} {} {}",
            shell_word(family.tag_pattern.as_str()),
            packages.join(" "),
            files.join(" ")
        )),
        ..RenderedStep::generated()
    });
    if !source.tag_push {
        only_while_newest(&mut steps);
    }
    RenderedJob {
        permissions: permissions(&[("contents", "read")]),
        outputs: ["tag", "commit", "build"]
            .into_iter()
            .map(|name| {
                (
                    name.to_owned(),
                    format!("${{{{ steps.{TAG_STEP}.outputs.{name} }}}}"),
                )
            })
            .collect(),
        timeout_minutes: TAG_JOB_BASE_MINUTES,
        steps,
        needs: ["gate".to_owned(), VERSIONS_JOB.to_owned()]
            .into_iter()
            .chain(tag_needs(plan))
            .collect(),
        environment_note: source.tag_push.then(|| {
            let (before, after) = family.tag_affixes();
            format!(
                "A tag push deploys from the tag ref: the release environment must allow {} in its deployment branch and tag policy, or this job never starts.",
                format_args!("{before}*{after}")
            )
        }),
        ..after_the_gate_with("family", source.passed, source.runners)
    }
}

fn build(
    binary: &BinaryPlan,
    platform: velnor_release::ReleaseTarget,
    helper: &HelperRelease,
    private: Option<&PrivateSources>,
    source: &Source,
    mbx: bool,
    tools: &BuildTools,
) -> RenderedJob {
    let runner = binary.runner(platform, source.runners);
    let reference = format!("refs/tags/${{{{ {TAG_OUTPUT} }}}}");
    let tag = format!("${{{{ {TAG_OUTPUT} }}}}");
    let check = RenderedStep {
        env: variables(&[
            ("VERIFIED", source.verified),
            ("FAMILY", &format!("${{{{ {COMMIT_OUTPUT} }}}}")),
            ("CHECKED_OUT", "${{ steps.source.outputs.commit }}"),
        ]),
        ..RenderedStep::command(
            "Check that the family tag is on the verified commit itself".to_owned(),
            FAMILY_CHECK_RUN.to_owned(),
            Trust::Generated,
        )
    };
    RenderedJob {
        permissions: crate::release_binaries::build_permissions(private),
        env: isolation_env(),
        runs_on: runner.to_owned(),
        timeout_minutes: BUILD_TIMEOUT_MINUTES,
        continue_on_error: is_optional(binary, platform),
        steps: build_steps(
            binary,
            platform,
            BuildContext {
                source: &reference,
                same_commit: check,
                tag: &tag,
                private: private.map(|sources| Private { helper, sources }),
                helper,
                mbx,
                tools,
                runner,
            },
        ),
        ..after_the_family(
            &format!("build-{}-{}", binary.package, platform.file_suffix()),
            Vec::new(),
            source,
        )
    }
}

fn tap_linux_x64_assets(plan: &ReleasePlan, tap: &TapPlan) -> String {
    let pairs: Vec<(&str, String)> = tap
        .formulas
        .iter()
        .filter_map(|formula| {
            plan.binaries
                .iter()
                .find(|binary| binary.bin == formula.as_str())
                .map(|binary| {
                    (
                        formula.as_str(),
                        binary.archive_asset_template(ReleaseTarget::LinuxX64),
                    )
                })
        })
        .collect();
    serde_json::to_string(&pairs).unwrap_or_else(|_| "[]".to_owned())
}
