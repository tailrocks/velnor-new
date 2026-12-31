// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::PreflightCommand;

use crate::rules::RenderedStep;
use crate::steps::RUN;

pub(crate) fn preflight_step(command: PreflightCommand) -> RenderedStep {
    let (name, run) = match command {
        PreflightCommand::Format => ("Format", format!("{RUN} cargo-fmt --all --check")),
        PreflightCommand::Locked => (
            "Check the lockfile",
            format!("{RUN} cargo metadata --locked --format-version 1 > /dev/null"),
        ),
    };
    RenderedStep {
        name: name.to_owned(),
        run: Some(run),
        ..RenderedStep::configured()
    }
}
