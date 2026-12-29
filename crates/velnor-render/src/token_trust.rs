// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::LintSyntax;

use crate::rules::{RenderedStep, RenderedWorkflow, Trust};
use crate::workflow::{ShellcheckMarks, yaml_step};
use crate::yaml::{Yaml, emit, entry};

fn listed(steps: &[RenderedStep], trust: Trust, syntax: LintSyntax) -> Yaml {
    Yaml::Seq(
        steps
            .iter()
            .filter(|step| step.trust == trust)
            .map(|step| yaml_step(step, ShellcheckMarks::Jobs, syntax))
            .collect(),
    )
}

#[must_use]
pub fn trusted_steps(workflow: &RenderedWorkflow, syntax: LintSyntax) -> String {
    let jobs = workflow
        .jobs
        .iter()
        .map(|job| {
            (
                job.id.clone(),
                Yaml::Map(vec![
                    entry("steps", listed(&job.steps, Trust::Generated, syntax)),
                    entry("exceptions", listed(&job.steps, Trust::ThirdParty, syntax)),
                ]),
            )
        })
        .collect();
    emit(&[entry("jobs", Yaml::Map(jobs))], syntax)
}
