// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{BuildFiles, BuildTools, ReleaseCargo};

use crate::mise_digest::pinned_sha256;
use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Trust, Value};
use crate::steps::MISE;
use velnor_model::MISE_VERSION;

pub(crate) const ISOLATION: &str = "--no-config --no-env --no-hooks";
pub(crate) const ISOLATION_ENV: [&str; 3] = ["MISE_NO_CONFIG", "MISE_NO_ENV", "MISE_NO_HOOKS"];
pub(crate) const INSTALL: &str =
    "mise -C \"$RUNNER_TEMP/mise-release\" --no-env --no-hooks install --locked";
const FOLDER: &str = "$RUNNER_TEMP/mise-release";

pub(crate) const AUTO_INSTALL_ENV: &str = "MISE_AUTO_INSTALL";

pub(crate) fn project_toolchain_env(tools: &BuildTools) -> Vec<(String, Value)> {
    vec![(
        "RUSTUP_TOOLCHAIN".to_owned(),
        Value::Text(tools.rust_version().to_owned()),
    )]
}

pub(crate) fn isolation_env() -> Vec<(String, Value)> {
    ISOLATION_ENV
        .iter()
        .map(|name| ((*name).to_owned(), Value::Text("1".to_owned())))
        .chain([(AUTO_INSTALL_ENV.to_owned(), Value::Text("0".to_owned()))])
        .collect()
}

pub(crate) fn install_mise_binary() -> RenderedStep {
    let off = |name: &str| (name.to_owned(), Value::Bool(false));
    RenderedStep {
        name: "Install mise".to_owned(),
        uses: Some(MISE.to_owned()),
        with: vec![
            ("version".to_owned(), Value::Text(MISE_VERSION.to_owned())),
            ("sha256".to_owned(), pinned_sha256()),
            off("install"),
            off("cache"),
            off("env"),
            off("export_path"),
            off("add_shims_to_path"),
            (
                "working_directory".to_owned(),
                Value::Expr("${{ runner.temp }}".to_owned()),
            ),
        ],
        ..RenderedStep::generated()
    }
}

fn words(requests: &[&str]) -> String {
    requests
        .iter()
        .map(|request| shell_word(request))
        .collect::<Vec<_>>()
        .join(" ")
}

fn write(name: &str, variable: &str, content: String, command: String) -> RenderedStep {
    RenderedStep {
        name: name.to_owned(),
        env: vec![(variable.to_owned(), Value::Text(content))],
        run: Some(command),
        ..RenderedStep::generated()
    }
}

pub(crate) fn configured(step: RenderedStep) -> RenderedStep {
    RenderedStep {
        trust: Trust::Configured,
        ..step
    }
}

pub(crate) fn tool_steps(tools: &BuildTools, zigbuild: bool, runner: &str) -> Vec<RenderedStep> {
    tool_steps_for_files(&tools.files(zigbuild, runner))
}

pub(crate) fn tool_steps_for_files(files: &BuildFiles) -> Vec<RenderedStep> {
    let mut steps = vec![configured(install_mise_binary())];
    steps.extend(tool_steps_for_files_after_mise(files));
    steps
}

pub(crate) fn tool_steps_after_mise(
    tools: &BuildTools,
    zigbuild: bool,
    runner: &str,
) -> Vec<RenderedStep> {
    tool_steps_for_files_after_mise(&tools.files(zigbuild, runner))
}

pub(crate) fn tool_steps_for_files_after_mise(files: &BuildFiles) -> Vec<RenderedStep> {
    let steps = vec![
        RenderedStep {
            name: "Make the build tools folder".to_owned(),
            run: Some(format!("mkdir \"{FOLDER}\"")),
            ..RenderedStep::generated()
        },
        RenderedStep {
            name: "Write an empty mise config".to_owned(),
            run: Some(format!(": > \"{FOLDER}/empty.toml\"")),
            ..RenderedStep::generated()
        },
        write(
            "Write the build tools config",
            "VELNOR_MISE_CONFIG",
            files.config.clone(),
            format!("printf '%s\\n' \"$VELNOR_MISE_CONFIG\" > \"{FOLDER}/mise.toml\""),
        ),
        write(
            "Write the build tools lock",
            "VELNOR_MISE_LOCK",
            files.lock.clone(),
            format!(
                "printf 'lockfile_version = 3\\n%s\\n' \"$VELNOR_MISE_LOCK\" > \"{FOLDER}/mise.lock\""
            ),
        ),
        RenderedStep {
            name: "Install the build tools".to_owned(),
            env: vec![
                ("MISE_NO_CONFIG".to_owned(), Value::Text("false".to_owned())),
                (
                    "MISE_TRUSTED_CONFIG_PATHS".to_owned(),
                    Value::Expr("${{ runner.temp }}/mise-release".to_owned()),
                ),
                (
                    "MISE_GLOBAL_CONFIG_FILE".to_owned(),
                    Value::Expr("${{ runner.temp }}/mise-release/empty.toml".to_owned()),
                ),
                (
                    "MISE_SYSTEM_CONFIG_FILE".to_owned(),
                    Value::Expr("${{ runner.temp }}/mise-release/empty.toml".to_owned()),
                ),
                (
                    "MISE_CEILING_PATHS".to_owned(),
                    Value::Expr("${{ runner.temp }}".to_owned()),
                ),
            ],
            run: Some(INSTALL.to_owned()),
            ..RenderedStep::generated()
        },
    ];
    steps.into_iter().map(configured).collect()
}

pub(crate) fn exec(requests: &[&str], command: &str) -> String {
    format!("mise {ISOLATION} exec {} -- {command}", words(requests))
}

pub(crate) fn cargo(tools: &BuildTools, zigbuild: bool, runner: &str) -> String {
    let subcommand = if zigbuild {
        ReleaseCargo::Zigbuild
    } else {
        ReleaseCargo::Build
    }
    .subcommand();
    exec(
        &tools.build_requests(zigbuild, runner),
        &format!("cargo {subcommand}"),
    )
}
