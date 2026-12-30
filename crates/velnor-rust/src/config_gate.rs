// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::{
    JobAuthorityRouting, MisePlatform, RunnerLabel, RustCiConfig, names_known_github_runner,
};

use crate::config_hosting::HostingError;
use crate::error::Reason;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum RawGate {
    Label(String),
    Declared(RawDeclared),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawDeclared {
    labels: Vec<String>,
    ephemeral: Option<bool>,
}

impl RawGate {
    pub(crate) fn ephemeral_labels(self) -> Option<Vec<String>> {
        match self {
            Self::Declared(declared) if declared.ephemeral == Some(true) => Some(declared.labels),
            Self::Declared(_) | Self::Label(_) => None,
        }
    }
}

const GATE_MAY_EQUAL: [&str; 2] = ["gate_runner", "image.control_runner"];

const TRUSTED_DISTINCT_FROM: [&str; 6] = [
    "runner",
    "fork_runner",
    "cleanup_runner",
    "crates_mirror.runner",
    "test_groups.runner",
    "test_lane.runner",
];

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
    runner: &RunnerLabel,
) -> Result<RunnerLabel, Reason> {
    let declared = match configured {
        None => return Ok(runner.clone()),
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
    if names_known_github_runner(gate.as_str()) {
        return Err(Reason::Hosting(HostingError::GateHosted(
            gate.as_str().to_owned(),
        )));
    }
    let refused = || Reason::InvalidValue {
        key: "gate_runner",
        value: gate.as_str().to_owned(),
    };
    if lock_platform(&gate) != lock_platform(runner)
        || lock_platform(&gate).as_deref() != Some("linux-x64")
    {
        return Err(refused());
    }
    Ok(gate)
}

pub(crate) fn checked(config: RustCiConfig, gate_declared: bool) -> Result<RustCiConfig, Reason> {
    if gate_declared && config.job_authority_routing == JobAuthorityRouting::On {
        return Err(Reason::Hosting(HostingError::GateRouted));
    }
    let pools: Vec<(&'static str, &RunnerLabel)> = config.runner_keys().collect();
    let gate = &config.gate_runner;
    let shares = pools
        .iter()
        .find(|(key, label)| gate_declared && !GATE_MAY_EQUAL.contains(key) && same(label, gate));
    if let Some((key, _)) = shares {
        return Err(Reason::Hosting(HostingError::GateShares {
            gate: gate.as_str().to_owned(),
            key,
        }));
    }
    let trusted_shares = pools.iter().find(|(key, label)| {
        key.ends_with("trusted_runner")
            && pools.iter().any(|(other, other_label)| {
                TRUSTED_DISTINCT_FROM.contains(other) && same(label, other_label)
            })
    });
    if let Some((key, label)) = trusted_shares {
        return Err(Reason::InvalidValue {
            key,
            value: label.as_str().to_owned(),
        });
    }
    Ok(config)
}
