// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::HelperCommand;

use crate::rules::RenderedStep;
use crate::steps::RUN;

pub(crate) fn direct(command: HelperCommand) -> Option<RenderedStep> {
    let (name, run) = match command {
        HelperCommand::CheckFormat => ("Format", format!("{RUN} cargo-fmt --all --check")),
        HelperCommand::CheckLocked => (
            "Check the lockfile",
            format!("{RUN} cargo metadata --locked --format-version 1 > /dev/null"),
        ),
        _ => return None,
    };
    Some(RenderedStep {
        name: name.to_owned(),
        run: Some(run),
        ..RenderedStep::configured()
    })
}
