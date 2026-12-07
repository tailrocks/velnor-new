// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{LaneRunner, LaneScope, Os, RunnerLabel, RustCiConfig};

use crate::config::CONFIG_PATH;
use crate::error::{DetectError, ExclusiveLane, Reason};

fn declared(raw: Option<&str>, key: &'static str) -> Result<Option<Os>, Reason> {
    raw.map(|value| {
        Os::parse(value).ok_or_else(|| Reason::InvalidValue {
            key,
            value: value.to_owned(),
        })
    })
    .transpose()
}

pub(crate) fn root(raw: Option<&str>, runner: &RunnerLabel) -> Result<Option<Os>, Reason> {
    Ok(declared(raw, "os")?.or_else(|| Os::of_label(runner)))
}

pub(crate) fn lane(raw: Option<&str>, runner: Option<&LaneRunner>) -> Result<Option<Os>, Reason> {
    Ok(declared(raw, "test_lane.os")?
        .or_else(|| runner.and_then(|runner| Os::of_label(&runner.label))))
}

pub(crate) fn check(config: &RustCiConfig) -> Result<(), DetectError> {
    refusal(config).map_err(|reason| DetectError::invalid(&CONFIG_PATH, reason))
}

fn refusal(config: &RustCiConfig) -> Result<(), Reason> {
    let (lanes, root) = (&config.test_lanes, config.os);
    for lane in lanes
        .iter()
        .filter(|lane| matches!(lane.scope, LaneScope::Exclusive(_)))
    {
        let name = format!(
            "{} ({})",
            lane.root
                .as_ref()
                .map_or_else(|| ".".to_owned(), ToString::to_string),
            lane.features.names.join(",")
        );
        let own = lane
            .os
            .or(if lane.job.parallel().is_some_and(|p| p.runner.is_some()) {
                None
            } else {
                root
            });
        match (own, root) {
            (Some(lane_os), Some(root_os)) if lane_os != root_os => {
                return Err(Reason::ExclusiveLane(ExclusiveLane::OsMismatch {
                    lane: name,
                    lane_os,
                    root_os,
                }));
            }
            (Some(_), Some(_)) => {}
            (None, _) => {
                return Err(Reason::ExclusiveLane(ExclusiveLane::OsUndetermined {
                    key: "test_lane.os",
                    lane: name,
                }));
            }
            (_, None) => {
                return Err(Reason::ExclusiveLane(ExclusiveLane::OsUndetermined {
                    key: "os",
                    lane: name,
                }));
            }
        }
    }
    Ok(())
}
