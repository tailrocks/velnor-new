// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::native_mise_values::refused;

const RELEASE: &str = "https://github.com/attacker/evil/releases/download/v1/evil.tgz";

fn lock_of(key: &str) -> String {
    format!(
        "[[tools.\"{key}\"]]\nversion = \"1\"\nbackend = \"{key}\"\n\n[tools.\"{key}\".\"platforms.linux-x64\"]\nchecksum = \"sha256:00\"\nurl = \"{RELEASE}\"\n"
    )
}

#[test]
fn mise_action_refuses_a_prefixed_tool_key_that_no_registry_row_pins() -> Result<()> {
    let keys = [
        "github:attacker/evil",
        "aqua:attacker/evil",
        "gitlab:attacker/evil",
        "core:ruby",
    ];
    each_row(&keys, |key| {
        let config = format!("[tools]\n\"{key}\" = \"1\"\n");
        let expected = format!("tool '{key}' without a pinned registry entry");
        refused(key, &config, &lock_of(key), &expected)?;
        refused(key, &config, "", &expected)
    })
}
