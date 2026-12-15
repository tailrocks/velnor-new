// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{DenyCheck, LintCommand, RepoPath};

use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Value};

pub(crate) fn lint_step(command: &LintCommand) -> RenderedStep {
    match command {
        LintCommand::Jactionlint { config, shellcheck } => {
            let mut words = vec!["jactionlint".to_owned()];
            words.extend(config.iter().map(|path| format!("--config-file {path}")));
            words.extend(
                [
                    "--format github",
                    "--strict-exit",
                    "--no-online",
                    "--no-color",
                    "--pyflakes=",
                ]
                .map(str::to_owned),
            );
            words.push(
                if *shellcheck {
                    "--shellcheck=shellcheck"
                } else {
                    "--shellcheck="
                }
                .to_owned(),
            );
            RenderedStep {
                name: "Lint the workflows".to_owned(),
                run: Some(words.join(" ")),
                ..RenderedStep::generated()
            }
        }
        LintCommand::Alint { config } => RenderedStep {
            name: "Run alint".to_owned(),
            run: Some(format!(
                "alint --format github --config {config} --fail-on-warning check ."
            )),
            ..RenderedStep::generated()
        },
        LintCommand::Probe(script) => RenderedStep {
            name: format!("Run {script}"),
            run: Some(format!("bash {script}")),
            ..RenderedStep::generated()
        },
        LintCommand::SecretScan { allow } => RenderedStep {
            name: "Scan for committed key patterns".to_owned(),
            run: Some(
                std::iter::once("velnor-ci scan-secrets".to_owned())
                    .chain(
                        allow
                            .iter()
                            .map(|path| format!("--allow {}", shell_word(path.as_str()))),
                    )
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            ..RenderedStep::generated()
        },
        LintCommand::MiseTask(task) => RenderedStep {
            name: format!("Run the mise task {task}"),
            run: Some(format!("mise run --force --skip-tools {task}")),
            ..RenderedStep::generated()
        },
        LintCommand::HelperGateTests { bun } => RenderedStep {
            name: "Run the helper-gate regression suites".to_owned(),
            run: Some(format!(
                "mise --no-config --no-env --no-hooks exec bun@{bun} -- bun --no-env-file --config=/dev/null test ./scripts/*helper-gates*.test.ts"
            )),
            ..RenderedStep::generated()
        },
        LintCommand::HelperGates { bun } => RenderedStep {
            name: "Run the base-owned helper gates".to_owned(),
            run: Some(format!(
                "mise --no-config --no-env --no-hooks exec bun@{bun} -- bun --no-env-file --config=/dev/null -e \"$VELNOR_HELPER_GATES_CI\""
            )),
            env: vec![(
                "VELNOR_HELPER_GATES_CI".to_owned(),
                Value::Text(include_str!("helper_gates_ci.ts").to_owned()),
            )],
            ..RenderedStep::generated()
        },
    }
}

pub(crate) fn deny(
    manifest: &RepoPath,
    config: Option<&RepoPath>,
    checks: Option<&[DenyCheck]>,
) -> (String, String, Vec<(String, Value)>) {
    let directory = manifest.parent();
    let name = directory.as_ref().map_or_else(
        || "Dependency policy".to_owned(),
        |directory| format!("Dependency policy ({directory})"),
    );
    let manifest_arg = directory.map_or_else(String::new, |_| {
        format!(
            " --manifest-path '{}'",
            manifest.as_str().replace('\'', "'\\''")
        )
    });
    let config_arg = config.map_or_else(String::new, |path| {
        format!(" --config '{}'", path.as_str().replace('\'', "'\\''"))
    });
    let checks_arg: String = checks
        .unwrap_or_default()
        .iter()
        .map(|check| [" ", check.name()].concat())
        .collect();
    (
        name,
        format!("cargo-deny{manifest_arg}{config_arg} --locked check{checks_arg}"),
        vec![],
    )
}

#[cfg(test)]
#[path = "lint_steps_tests.rs"]
mod tests;
