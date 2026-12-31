// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CratesMirror, GroupFilter, HelperCommand, InputsCli, LaneFeatures, MBX_ACTION_RELEASE,
    MERGE_GROUP_STEP, PrepareLocks, RepoPath,
};

use crate::base_steps::base_age;
use crate::gate::{MERGE_GROUP_ASKED_ON, PLAN_STEP, REPLAN_STEP};
use crate::pinned_actions::{MR_BOXINGTON, MR_BOXINGTON_V1101, mr_boxington_locked_off};
use crate::release_steps::shell_word;
use crate::rules::{MAX_RUN_CHARACTERS, RenderedStep, Value};
use crate::steps::PREPARE_STEP;
const SCOPE_CACHE: &str = "\"${RUNNER_TEMP}/velnor-input-scopes-${GITHUB_JOB}.json\"";

pub(crate) fn restore_inputs_step(
    roots: &[(RepoPath, RepoPath)],
    directory: Option<&RepoPath>,
    cli: InputsCli,
) -> RenderedStep {
    if cli == InputsCli::PerRoot {
        return roots
            .first()
            .map_or_else(RenderedStep::generated, |(_, target)| {
                inputs_step("restore", target, directory, cli)
            });
    }
    let mut args = String::new();
    for (manifest, target) in roots {
        let root = root_directory(manifest);
        args.push_str(" --root-target ");
        args.push_str(&workspace_path(&root));
        args.push(' ');
        args.push_str(&workspace_path(target.as_str()));
    }
    let mut rendered = RenderedStep {
        name: "velnor-ci inputs restore".to_owned(),
        run: Some(format!(
            "velnor-ci inputs restore-all{args} --scope-cache {SCOPE_CACHE}"
        )),
        ..RenderedStep::generated()
    };
    if roots.iter().any(|(manifest, target)| {
        manifest.as_str().contains("${{") || target.as_str().contains("${{")
    }) || rendered
        .run
        .as_ref()
        .is_some_and(|run| run.chars().count() > MAX_RUN_CHARACTERS)
    {
        rendered.run = Some(format!(
            "velnor-ci inputs restore-all --roots-env VELNOR_INPUT_ROOTS --scope-cache {SCOPE_CACHE}"
        ));
        let entries = roots
            .iter()
            .map(|(manifest, target)| {
                format!(
                    "[\"{}\",\"{}\"]",
                    hex_path(&root_directory(manifest)),
                    hex_path(target.as_str())
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        rendered.env.push((
            "VELNOR_INPUT_ROOTS".to_owned(),
            Value::Text(format!("[{entries}]")),
        ));
    }
    rendered
}

pub(crate) fn restored_targets_step(
    targets: &[RepoPath],
    own_target: Option<&RepoPath>,
    expiry: velnor_model::BaseExpiry,
    target_dir_hoisted: bool,
    cli: InputsCli,
) -> RenderedStep {
    let mut rendered = helper_step(HelperCommand::Restored(expiry));
    if cli == InputsCli::PerRoot {
        rendered.env.push((
            "VELNOR_CACHE_TARGETS".to_owned(),
            Value::Text(
                targets
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        ));
        return rendered;
    }
    if target_dir_hoisted && own_target.is_some() {
        rendered.run = Some("velnor-ci restored --target-dir \"$CARGO_TARGET_DIR\"".to_owned());
    } else {
        let selected_targets = own_target.map_or(targets, std::slice::from_ref);
        let mut args = String::new();
        for target in selected_targets {
            args.push_str(" --target-dir ");
            args.push_str(&workspace_path(target.as_str()));
        }
        rendered.run = Some(format!("velnor-ci restored{args}"));
        if selected_targets
            .iter()
            .any(|target| target.as_str().contains("${{"))
            || rendered
                .run
                .as_ref()
                .is_some_and(|run| run.chars().count() > MAX_RUN_CHARACTERS)
        {
            rendered.run = Some("velnor-ci restored --targets-env VELNOR_INPUT_TARGETS".to_owned());
            let entries = selected_targets
                .iter()
                .map(|target| format!("\"{}\"", hex_path(target.as_str())))
                .collect::<Vec<_>>()
                .join(",");
            rendered.env.push((
                "VELNOR_INPUT_TARGETS".to_owned(),
                Value::Text(format!("[{entries}]")),
            ));
        }
    }
    rendered
}

fn root_directory(manifest: &RepoPath) -> String {
    manifest
        .parent()
        .map_or_else(|| ".".to_owned(), |path| path.to_string())
}

pub(crate) fn hex_path(path: &str) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(path.len() * 2);
    for byte in path.bytes() {
        encoded.push(char::from(DIGITS[usize::from(byte >> 4)]));
        encoded.push(char::from(DIGITS[usize::from(byte & 15)]));
    }
    encoded
}

fn workspace_path(path: &str) -> String {
    format!("\"${{GITHUB_WORKSPACE}}\"/{}", shell_word(path))
}

pub(crate) fn inputs_step(
    verb: &str,
    target: &RepoPath,
    directory: Option<&RepoPath>,
    cli: InputsCli,
) -> RenderedStep {
    let depth = directory.map_or(0, |dir| dir.as_str().split('/').count());
    let relative = format!("{}{}", "../".repeat(depth), target.as_str());
    if cli == InputsCli::PerRoot {
        return RenderedStep {
            name: format!("velnor-ci inputs {verb}"),
            run: Some(format!(
                "velnor-ci inputs {verb} --target-dir {}",
                shell_word(&relative)
            )),
            ..RenderedStep::generated()
        };
    }
    let mut rendered = RenderedStep {
        id: (verb == "save").then(|| "inputs_save".to_owned()),
        name: format!("velnor-ci inputs {verb}"),
        run: Some(format!(
            "velnor-ci inputs {verb} --target-dir {} --scope-cache {SCOPE_CACHE}",
            shell_word(&relative)
        )),
        ..RenderedStep::generated()
    };
    if relative.contains("${{")
        || rendered
            .run
            .as_ref()
            .is_some_and(|run| run.chars().count() > MAX_RUN_CHARACTERS)
    {
        rendered.run = Some(format!(
            "velnor-ci inputs {verb} --target-env VELNOR_INPUT_TARGET --scope-cache {SCOPE_CACHE}"
        ));
        rendered.env.push((
            "VELNOR_INPUT_TARGET".to_owned(),
            Value::Text(hex_path(&relative)),
        ));
    }
    rendered
}

pub(crate) fn audit_root_step(directory: Option<&RepoPath>) -> RenderedStep {
    let directory = directory.map_or(".", RepoPath::as_str);
    RenderedStep {
        name: format!("velnor-ci inputs audit --root {directory}"),
        run: Some(format!(
            "velnor-ci inputs audit --root {}",
            shell_word(directory)
        )),
        ..RenderedStep::generated()
    }
}

pub(crate) fn helper_step(command: HelperCommand) -> RenderedStep {
    let arguments = match command {
        HelperCommand::Plan => "plan",
        HelperCommand::PlanFull => "plan --full",
        HelperCommand::CheckMetadata => "check-metadata",
        HelperCommand::CheckFormat | HelperCommand::CheckLocked => unreachable!(),
        HelperCommand::Restored(..) => "restored",
        HelperCommand::InputsAudit => "inputs audit",
    };
    let (id, env) = match command {
        HelperCommand::Plan => (Some(PLAN_STEP), Vec::new()),
        HelperCommand::PlanFull => (Some(REPLAN_STEP), Vec::new()),
        HelperCommand::Restored(expiry) => (Some("restored"), base_age(expiry)),
        _ => (None, Vec::new()),
    };
    RenderedStep {
        name: format!("velnor-ci {arguments}"),
        id: id.map(str::to_owned),
        env,
        run: Some(match command {
            HelperCommand::Plan => format!("velnor-ci {arguments} --explain"),
            _ => format!("velnor-ci {arguments}"),
        }),
        ..RenderedStep::generated()
    }
}

pub(crate) fn test_groups_step(groups: &[GroupFilter], features: &LaneFeatures) -> RenderedStep {
    let mut run = format!(
        "velnor-ci test-groups check{}",
        crate::cargo::feature_flag(&features.names)
    );
    for group in groups {
        run.push_str(" --group ");
        run.push_str(&shell_word(&format!("{}={}", group.name, group.filter)));
    }
    RenderedStep {
        name: "velnor-ci test-groups check".to_owned(),
        run: Some(run),
        ..RenderedStep::configured()
    }
}

pub(crate) fn mirror_step(mirror: &CratesMirror) -> RenderedStep {
    RenderedStep {
    name: "Configure the crates mirror in $RUNNER_TEMP/velnor-cargo/config.toml".to_owned(),
    condition: Some("${{ runner.environment == 'self-hosted' && (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository) }}".to_owned()),
    run: Some(format!("velnor-ci crates-mirror --registry {} --cainfo {}", crate::release_steps::shell_word(&mirror.registry), crate::release_steps::shell_word(&mirror.cainfo))),
    ..RenderedStep::generated()
}
}

pub(crate) fn mbx_store_step() -> RenderedStep {
    RenderedStep {
        name: "velnor-ci mbx-store".to_owned(),
        run: Some("velnor-ci mbx-store".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) const MBX_ACTION_SHA: &str = "88acf2bb50552c7c508cbac13e5f8c576b95b1de";

pub const MBX_PRIVATE_RUN: &str = "echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx\" >> \"$GITHUB_ENV\"";

pub(crate) fn mbx_private_step() -> RenderedStep {
    RenderedStep {
        name: "Private mbx store".to_owned(),
        run: Some(MBX_PRIVATE_RUN.to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn mbx_local_step(kind: &velnor_model::StepKind) -> RenderedStep {
    match kind {
        velnor_model::StepKind::MbxPrivate => mbx_private_step(),
        _ => mbx_store_step(),
    }
}

pub(crate) const MBX_PIN_STEP: &str = "mbx-pin";

pub(crate) fn mbx_pin_step() -> RenderedStep {
    RenderedStep {
        name: "Read the mbx release from mise.toml".to_owned(),
        id: Some(MBX_PIN_STEP.to_owned()),
        run: Some("velnor-ci mise-pin mr-boxington".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn mbx_remote_step(from_pin: bool, use_current_pin: bool) -> RenderedStep {
    let pin = if use_current_pin {
        MR_BOXINGTON_V1101
    } else {
        MR_BOXINGTON
    };
    let locked = mr_boxington_locked_off(use_current_pin);
    let text = |key: &str, value: &str| (key.to_owned(), Value::Text(value.to_owned()));
    let expr = |key: &str, value: &str| (key.to_owned(), Value::Expr(value.to_owned()));
    let version = if from_pin {
        expr(
            "version",
            &format!("${{{{ steps.{MBX_PIN_STEP}.outputs.version }}}}"),
        )
    } else {
        text("version", MBX_ACTION_RELEASE)
    };
    RenderedStep {
        name: "Set up the mbx cache".to_owned(),
        uses: Some(format!("{}@{}", pin.action, pin.commit)),
        uses_comment: Some(pin.tag.to_owned()),
        // The action's post step inherits this, so save failures do not fail the lane.
        continue_on_error: true,
        with: vec![
            text("backend", "github"),
            text("github-cache-mode", "objects"),
            version,
            // Each job restores only its own generated prefixes.
            expr("cache-generation", "v1-${{ github.job }}"),
            // Same-repository pull requests save; fork pull requests never do.
            expr(
                "save-on-pull-request",
                "${{ github.event.pull_request.head.repo.full_name == github.repository }}",
            ),
            // Off: only non-default protected branches. Default-branch pushes
            // save by the action's built-in rule, which needs no input.
            text("save-on-protected-branch", "false"),
            text("save-on-workflow-dispatch", "false"),
        ]
        .into_iter()
        .chain(locked.iter().map(|key| text(key, "false")))
        .collect(),
        ..RenderedStep::configured()
    }
}

pub(crate) fn merge_group_step(required: &str) -> RenderedStep {
    RenderedStep {
        name: "velnor-ci merge-group-passed".to_owned(),
        id: Some(MERGE_GROUP_STEP.to_owned()),
        condition: Some(format!("${{{{ {MERGE_GROUP_ASKED_ON} }}}}")),
        continue_on_error: true,
        env: vec![
            (
                "GITHUB_TOKEN".to_owned(),
                crate::rules::Value::Expr("${{ github.token }}".to_owned()),
            ),
            (
                "VELNOR_REQUIRED_CHECK".to_owned(),
                crate::rules::Value::Text(required.to_owned()),
            ),
        ],
        run: Some("velnor-ci merge-group-passed".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn merge_queue_step() -> RenderedStep {
    RenderedStep {
        name: "velnor-ci merge-queue-check".to_owned(),
        condition: Some("${{ github.event_name == 'pull_request' }}".to_owned()),
        continue_on_error: true,
        env: vec![(
            "GITHUB_TOKEN".to_owned(),
            crate::rules::Value::Expr("${{ github.token }}".to_owned()),
        )],
        run: Some("velnor-ci merge-queue-check".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn components_step() -> RenderedStep {
    RenderedStep {
        name: "velnor-ci prepare components".to_owned(),
        run: Some("velnor-ci prepare --no-locks".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn prepare_step(locks: &PrepareLocks) -> RenderedStep {
    let mut run = "velnor-ci prepare".to_owned();
    match locks {
        PrepareLocks::All => {}
        PrepareLocks::Only(roots) if roots.is_empty() => run.push_str(" --no-locks"),
        PrepareLocks::Only(roots) => {
            for root in roots {
                run.push_str(" --lock-root ");
                run.push_str(root.as_str());
            }
        }
    }
    RenderedStep {
        name: "velnor-ci prepare".to_owned(),
        id: Some(PREPARE_STEP.to_owned()),
        run: Some(run),
        ..RenderedStep::generated()
    }
}
