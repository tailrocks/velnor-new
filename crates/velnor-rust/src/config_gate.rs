// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::{HostedRunners, MisePlatform, RunnerLabel, looks_github_hosted};

use crate::config_hosting::HostingError;
use crate::error::Reason;

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum RawGate {
    Label(String),
    Declared(RawDeclared),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDeclared {
    labels: Vec<String>,
    ephemeral: Option<bool>,
}

pub(crate) struct Facts<'a> {
    pub(crate) runner: &'a RunnerLabel,
    pub(crate) hosted: &'a HostedRunners,
    pub(crate) hosted_key: Option<bool>,
    pub(crate) code: Vec<(&'static str, &'a RunnerLabel)>,
}

fn undeclared(label: &str) -> Reason {
    Reason::Hosting(HostingError::GateUndeclared(label.to_owned()))
}

fn lock_platform(label: &RunnerLabel) -> Option<String> {
    MisePlatform::runner(label.as_str()).map(MisePlatform::lock_key)
}

fn same(left: &RunnerLabel, right: &RunnerLabel) -> bool {
    left.as_str().eq_ignore_ascii_case(right.as_str())
}

pub(crate) fn resolve(
    configured: Option<RawGate>,
    facts: &Facts<'_>,
) -> Result<RunnerLabel, Reason> {
    let declared = match configured {
        None => return Ok(facts.runner.clone()),
        Some(RawGate::Label(label)) => return Err(undeclared(&label)),
        Some(RawGate::Declared(declared)) => declared,
    };
    let [label_text] = declared.labels.as_slice() else {
        return Err(Reason::InvalidValue {
            key: "gate_runner",
            value: declared.labels.join(", "),
        });
    };
    if declared.ephemeral != Some(true) {
        return Err(undeclared(label_text));
    }
    let gate = crate::config_runner::label("gate_runner", label_text.clone())?;
    let refused = || Reason::InvalidValue {
        key: "gate_runner",
        value: gate.as_str().to_owned(),
    };
    if let Some((key, _)) = facts.code.iter().find(|(_, label)| same(label, &gate)) {
        return Err(Reason::Hosting(HostingError::GateShares {
            gate: gate.as_str().to_owned(),
            key,
        }));
    }
    if facts.hosted_key == Some(false) && looks_github_hosted(gate.as_str()) {
        return Err(refused());
    }
    if facts.hosted.contains(&gate) {
        return Err(refused());
    }
    let same_platform = lock_platform(&gate) == lock_platform(facts.runner);
    if !same_platform || lock_platform(&gate).as_deref() != Some("linux-x64") {
        return Err(refused());
    }
    Ok(gate)
}
