// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{BuildTools, ReleaseCargo};

use crate::mise_digest::pinned_sha256;
use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Value};
use crate::steps::{MISE, MISE_VERSION};

pub(crate) const ISOLATION: &str = "--no-config --no-env --no-hooks";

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
        ..RenderedStep::default()
    }
}

fn words(requests: &[&str]) -> String {
    requests
        .iter()
        .map(|request| shell_word(request))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn install_build_tools(requests: &[&str]) -> RenderedStep {
    RenderedStep {
        name: "Install the build tools".to_owned(),
        run: Some(format!("mise {ISOLATION} install {}", words(requests))),
        ..RenderedStep::default()
    }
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
