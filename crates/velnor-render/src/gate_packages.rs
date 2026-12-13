// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::Gate;

pub(crate) fn selects_packages(gate: &Gate, package_args: &str) -> String {
    let args = format!("format(' {{0}} ', {package_args})");
    gate.packages
        .iter()
        .map(|package| format!("contains({args}, ' -p {package} ')"))
        .chain([format!("contains({args}, ' --workspace ')")])
        .collect::<Vec<_>>()
        .join(" || ")
}
