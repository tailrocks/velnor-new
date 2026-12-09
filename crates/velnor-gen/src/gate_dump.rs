// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gate::HelperGate;
use velnor_model::helper_gates::ALL;

use crate::key_gates;

#[must_use]
pub fn helper_gates_tsv() -> String {
    let mut rows: Vec<String> = ALL
        .iter()
        .copied()
        .chain(key_gates().map(|row| row.gate))
        .map(row)
        .collect();
    rows.sort();
    rows.join("\n") + "\n"
}

fn row(gate: HelperGate) -> String {
    let via = gate.commit().map_or("-", |commit| commit.as_str());
    format!("{}\t{}\t{via}", gate.id(), gate.patch())
}
