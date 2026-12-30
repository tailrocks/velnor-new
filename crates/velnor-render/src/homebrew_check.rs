// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HOMEBREW_CHECK_WORKFLOW_PATH, HelperRelease, LintSyntax, MiseBinary};
use velnor_release::{CaskConfig, FormulaConfig, HomebrewConfig};

use super::RUNNER;
use crate::release_attest::GH_VERSION;
use crate::release_steps::{checkout, expression, install_tool, permissions, variables};
use crate::rules::{
    RenderedConcurrency, RenderedJob, RenderedStep, RenderedWorkflow, RuleViolation, Value,
    check_rules,
};
use crate::steps::install_helper;
use crate::workflow::{ShellcheckMarks, yaml_concurrency, yaml_job};
use crate::yaml::{Yaml, entry, text};

const CHECK_TIMEOUT_MINUTES: u16 = 30;
const CHECK_GROUP: &str = "formula-check-${{ github.event.pull_request.number }}";
const TAPS_DIR: &str = "/home/linuxbrew/.linuxbrew/Homebrew/Library/Taps";
const DETECT_RECORD_WITH: &str = "${{ runner.temp }}/velnor-homebrew-detect.json";
const LINUXBREW_BIN: &str = "/home/linuxbrew/.linuxbrew/bin";
const LINUX_PACKAGES_CONDITION: &str = "steps.verify.outputs.linux_packages != ''";

pub(super) fn render_check(
    config: &HomebrewConfig,
    helper: &HelperRelease,
    mise: Option<&MiseBinary>,
    syntax: LintSyntax,
) -> Result<String, Vec<RuleViolation>> {
    let job =
        crate::mise_digest::pin_to_runner_platform(check_job(config, helper), Some(helper), mise);
    let rendered = RenderedWorkflow { jobs: vec![job] };
    check_rules(&rendered)?;
    let workflow = [
        entry("name", text("Check formulas")),
        entry(
            "on",
            Yaml::Map(vec![entry("pull_request", Yaml::Map(Vec::new()))]),
        ),
        entry("permissions", Yaml::Map(Vec::new())),
        entry(
            "concurrency",
            yaml_concurrency(&RenderedConcurrency {
                group: CHECK_GROUP.to_owned(),
                cancel_in_progress: true,
                queue: None,
            }),
        ),
        entry(
            "jobs",
            Yaml::Map(
                rendered
                    .jobs
                    .iter()
                    .map(|job| (job.id.clone(), yaml_job(job, ShellcheckMarks::Jobs, syntax)))
                    .collect(),
            ),
        ),
    ];
    super::seal_checked(&HOMEBREW_CHECK_WORKFLOW_PATH, &workflow, syntax)
}

fn check_job(config: &HomebrewConfig, helper: &HelperRelease) -> RenderedJob {
    let mut steps = vec![
        install_helper(helper),
        install_tool(&format!("gh@{GH_VERSION}")),
        checkout("${{ github.sha }}", 2),
        verify_formulas(config),
    ];
    if config
        .formulas
        .iter()
        .any(|formula| !formula.linux_packages.is_empty())
    {
        steps.push(update_apt_index());
        steps.push(install_linux_packages());
    }
    steps.push(put_homebrew_on_path());
    steps.push(check_detected_versions());
    for formula in &config.formulas {
        steps.extend(formula_gates(config, formula));
    }
    for cask in &config.casks {
        steps.extend(cask_gates(config, cask));
    }
    RenderedJob {
        id: "formula-checks".to_owned(),
        name: Some("Formula checks".to_owned()),
        permissions: permissions(&[("contents", "read"), ("attestations", "read")]),
        runs_on: RUNNER.to_owned(),
        timeout_minutes: CHECK_TIMEOUT_MINUTES,
        steps,
        ..RenderedJob::default()
    }
}

fn verify_formulas(config: &HomebrewConfig) -> RenderedStep {
    let gated: String = config
        .formulas
        .iter()
        .map(|formula| formula.name.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let gated_casks: String = config
        .casks
        .iter()
        .map(|cask| cask.name.as_str())
        .collect::<Vec<_>>()
        .join(",");
    RenderedStep {
        id: Some("verify".to_owned()),
        name: "Verify the formulas".to_owned(),
        env: vec![
            (
                "GITHUB_TOKEN".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            ),
            (
                "VELNOR_GH_VERSION".to_owned(),
                Value::Text(GH_VERSION.to_owned()),
            ),
            ("GATED".to_owned(), Value::Text(gated)),
            ("GATED_CASKS".to_owned(), Value::Text(gated_casks)),
            ("TAPS".to_owned(), Value::Text(TAPS_DIR.to_owned())),
            (
                "DETECT_RECORD".to_owned(),
                Value::Expr(DETECT_RECORD_WITH.to_owned()),
            ),
        ],
        run: Some(
            "velnor-ci homebrew verify --gated=\"$GATED\" --gated-casks=\"$GATED_CASKS\" --stage-taps-under=\"$TAPS\" --detect-record=\"$DETECT_RECORD\"".to_owned(),
        ),
        ..RenderedStep::generated()
    }
}

fn update_apt_index() -> RenderedStep {
    RenderedStep {
        name: "Update the package index".to_owned(),
        condition: Some(expression(LINUX_PACKAGES_CONDITION)),
        run: Some("sudo apt-get update".to_owned()),
        ..RenderedStep::generated()
    }
}

fn install_linux_packages() -> RenderedStep {
    RenderedStep {
        name: "Install the Linux packages".to_owned(),
        condition: Some(expression(LINUX_PACKAGES_CONDITION)),
        env: variables(&[("PACKAGES", "${{ steps.verify.outputs.linux_packages }}")]),
        run: Some(
            "sudo apt-get satisfy --yes --no-install-recommends --no-remove \"$PACKAGES\""
                .to_owned(),
        ),
        ..RenderedStep::generated()
    }
}

fn put_homebrew_on_path() -> RenderedStep {
    RenderedStep {
        name: "Put Homebrew on the PATH".to_owned(),
        run: Some(format!("echo \"{LINUXBREW_BIN}\" >> \"$GITHUB_PATH\"")),
        ..RenderedStep::generated()
    }
}

fn homebrew_env() -> Vec<(String, Value)> {
    vec![
        (
            "HOMEBREW_NO_AUTO_UPDATE".to_owned(),
            Value::Text("1".to_owned()),
        ),
        (
            "HOMEBREW_NO_ANALYTICS".to_owned(),
            Value::Text("1".to_owned()),
        ),
    ]
}

fn check_detected_versions() -> RenderedStep {
    let mut env = homebrew_env();
    env.push((
        "DETECT_RECORD".to_owned(),
        Value::Expr("${{ steps.verify.outputs.detect_record }}".to_owned()),
    ));
    RenderedStep {
        name: "Check the detected versions".to_owned(),
        condition: Some(expression("steps.verify.outputs.detect_record != ''")),
        env,
        run: Some(
            "velnor-ci homebrew check-detected-versions --record=\"$DETECT_RECORD\"".to_owned(),
        ),
        ..RenderedStep::generated()
    }
}

fn formula_gates(config: &HomebrewConfig, formula: &FormulaConfig) -> Vec<RenderedStep> {
    let name = formula.name.as_str();
    let condition = expression(&format!(
        "steps.verify.outputs['formula-{name}'] == 'changed'"
    ));
    let mut env = homebrew_env();
    env.push((
        "TAP".to_owned(),
        Value::Expr("${{ steps.verify.outputs.tap }}".to_owned()),
    ));
    let gate = |step_name: String, command: String| RenderedStep {
        name: step_name,
        condition: Some(condition.clone()),
        env: env.clone(),
        run: Some(command),
        ..RenderedStep::generated()
    };
    let mut steps = vec![gate(
        format!("Trust {name}"),
        format!("brew trust --formula \"$TAP/{name}\""),
    )];
    if !formula.conflicts_with.is_empty() {
        for peer in config.conflict_component(&formula.name) {
            let peer_name = peer.name.as_str();
            steps.push(gate(
                format!("Trust {peer_name} for {name}"),
                format!("brew trust --formula \"$TAP/{peer_name}\""),
            ));
        }
    }
    steps.extend([
        gate(
            format!("Style {name}"),
            format!("brew style --formula \"$TAP/{name}\""),
        ),
        gate(
            format!("Audit {name}"),
            format!("brew audit --strict --formula \"$TAP/{name}\""),
        ),
        gate(
            format!("Install {name}"),
            format!("brew install --formula \"$TAP/{name}\""),
        ),
        gate(format!("Test {name}"), format!("brew test \"$TAP/{name}\"")),
        gate(
            format!("Uninstall {name}"),
            format!("brew uninstall --formula \"$TAP/{name}\""),
        ),
    ]);
    steps
}

fn cask_gates(config: &HomebrewConfig, cask: &CaskConfig) -> Vec<RenderedStep> {
    let name = cask.name.as_str();
    let condition = expression(&format!("steps.verify.outputs['cask-{name}'] == 'changed'"));
    let mut env = homebrew_env();
    env.push((
        "TAP".to_owned(),
        Value::Expr("${{ steps.verify.outputs.tap }}".to_owned()),
    ));
    let gate = |step_name: String, command: String| RenderedStep {
        name: step_name,
        condition: Some(condition.clone()),
        env: env.clone(),
        run: Some(command),
        ..RenderedStep::generated()
    };
    let mut steps = vec![gate(
        format!("Trust cask {name}"),
        format!("brew trust --cask \"$TAP/{name}\""),
    )];
    if !cask.conflicts_with.is_empty() {
        for peer in config.cask_conflict_component(&cask.name) {
            let peer_name = peer.name.as_str();
            steps.push(gate(
                format!("Trust cask {peer_name} for {name}"),
                format!("brew trust --cask \"$TAP/{peer_name}\""),
            ));
        }
    }
    steps.extend([
        gate(
            format!("Style cask {name}"),
            format!("brew style --cask \"$TAP/{name}\""),
        ),
        gate(
            format!("Audit cask {name}"),
            format!(
                "brew audit --strict --cask --os={} \"$TAP/{name}\"",
                cask.audit_os().codename()
            ),
        ),
    ]);
    steps
}
