// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CargoCommand, LaneFeatures, PackageName, RustMember, RustRoot};

use crate::config_test_lane::LaneJobPlan;

pub(crate) fn gated_packages(root: &RustRoot, lane: &LaneJobPlan) -> Vec<PackageName> {
    let mut packages = lane.packages.clone();
    let checks = lane.commands.iter().any(|command| {
        matches!(
            command,
            CargoCommand::ClippyFeatures { .. } | CargoCommand::DocFeatures { .. }
        )
    });
    if checks {
        for member in &root.members {
            if covers(&lane.features, member) && !packages.contains(&member.name) {
                packages.push(member.name.clone());
            }
        }
    }
    packages
}

fn covers(features: &LaneFeatures, member: &RustMember) -> bool {
    features.all
        || features.no_default
        || features
            .names
            .iter()
            .any(|name| match name.split_once('/') {
                Some((package, _)) => member.name.as_str() == package,
                None => member.features.contains(name),
            })
}
