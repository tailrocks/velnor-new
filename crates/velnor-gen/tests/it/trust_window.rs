// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::release_token_order::{jobs, private_mint, steps, token_precedes_untrusted};

pub(crate) fn verdict(_config: &str, tree: &Value) -> Result<(), String> {
    let mut minters = 0;
    for (id, job) in jobs(tree).map_err(|error| error.to_string())? {
        if steps(job).iter().any(private_mint) {
            minters += 1;
            token_precedes_untrusted(steps(job)).map_err(|error| format!("{id}: {error}"))?;
        }
    }
    if minters == 0 {
        return Err("no job mints the private token".into());
    }
    Ok(())
}
