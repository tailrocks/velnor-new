// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::HelperRelease;
use velnor_release::{FormulaName, TapPlan};

use crate::release::ENVIRONMENT;
use crate::release_binaries::PUBLISH_TIMEOUT_MINUTES;
use crate::release_family::{TAG_OUTPUT, after_the_family};
use crate::release_source::Source;
use crate::release_steps::{APP_STEP, APP_TOKEN_OUTPUT, expression, shell_word, variables};
use crate::rules::{RenderedJob, RenderedStep};
use crate::steps::install_helper;

pub(crate) struct Preflight {
    pub(crate) steps: Vec<RenderedStep>,
    pub(crate) gate: String,
}

pub(crate) fn notify_timeout_minutes(formulas: &[FormulaName], casks: &[FormulaName]) -> u16 {
    let count = u16::try_from(formulas.len().saturating_add(casks.len())).unwrap_or(u16::MAX);
    PUBLISH_TIMEOUT_MINUTES.saturating_add(count)
}

pub(crate) fn notify_steps(
    tap: &TapPlan,
    helper: &HelperRelease,
    formulas: &[FormulaName],
    casks: &[FormulaName],
    tag: &str,
    preflight: Option<Preflight>,
) -> Vec<RenderedStep> {
    let (preflight_steps, gate) = match preflight {
        Some(preflight) => (preflight.steps, Some(preflight.gate)),
        None => (Vec::new(), None),
    };
    let mut steps = vec![install_helper(helper)];
    steps.extend(preflight_steps);
    let owner = shell_word(tap.repo.owner());
    let repo_name = shell_word(tap.repo.name());
    let app_id_expr = format!("${{{{ secrets.{} }}}}", tap.app_id_secret);
    let app_key_expr = format!("${{{{ secrets.{} }}}}", tap.app_key_secret);
    steps.push(RenderedStep {
        id: Some(APP_STEP.to_owned()),
        name: "Create the tap dispatch App token".to_owned(),
        condition: gate.as_deref().map(expression),
        env: variables(&[
            ("VELNOR_APP_CLIENT_ID", &app_id_expr),
            ("VELNOR_APP_PRIVATE_KEY", &app_key_expr),
            ("VELNOR_API_URL", "${{ github.api_url }}"),
        ]),
        run: Some(format!(
            "velnor-ci app-token --owner={owner} --repository={repo_name} --permission=actions:write"
        )),
        ..RenderedStep::generated()
    });
    let dispatch_condition = dispatch_condition(gate.as_deref());
    for formula in formulas {
        steps.push(dispatch_step(
            &format!("Start the update of {formula}"),
            &dispatch_condition,
            tag,
            &format!(
                "velnor-ci homebrew dispatch --tap={owner}/{repo_name} --formula={} --tag=\"$TAG\"",
                shell_word(formula.as_str())
            ),
        ));
    }
    for cask in casks {
        steps.push(dispatch_step(
            &format!("Start the update of cask {cask}"),
            &dispatch_condition,
            tag,
            &format!(
                "velnor-ci homebrew dispatch --tap={owner}/{repo_name} --cask={} --tag=\"$TAG\"",
                shell_word(cask.as_str())
            ),
        ));
    }
    steps
}

fn dispatch_step(name: &str, condition: &str, tag: &str, run: &str) -> RenderedStep {
    RenderedStep {
        name: name.to_owned(),
        condition: Some(expression(condition)),
        env: variables(&[("GITHUB_TOKEN", APP_TOKEN_OUTPUT), ("TAG", tag)]),
        run: Some(run.to_owned()),
        ..RenderedStep::generated()
    }
}

fn dispatch_condition(gate: Option<&str>) -> String {
    let base = "!cancelled() && steps.app.outcome == 'success' && steps.app.outputs.token != ''";
    match gate {
        Some(gate) => format!("{gate} && {base}"),
        None => base.to_owned(),
    }
}

pub(crate) fn notify_tap(tap: &TapPlan, helper: &HelperRelease, source: &Source) -> RenderedJob {
    let tag = format!("${{{{ {TAG_OUTPUT} }}}}");
    RenderedJob {
        no_permissions: true,
        environment: Some(ENVIRONMENT.to_owned()),
        runs_on: source.runners.hosted().to_owned(),
        timeout_minutes: notify_timeout_minutes(&tap.formulas, &tap.casks),
        steps: notify_steps(tap, helper, &tap.formulas, &tap.casks, &tag, None),
        ..after_the_family("notify-tap", vec!["publish-family".to_owned()], source)
    }
}
