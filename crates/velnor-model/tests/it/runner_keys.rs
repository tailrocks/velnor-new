// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ReleaseRunners, RustCiConfig};

#[test]
fn an_unset_gate_runner_defaults_to_the_runner_and_is_not_declared() {
    let config = RustCiConfig::default_for(ReleaseRunners::Ubuntu2604);
    assert!(!config.gate_declared());
}
