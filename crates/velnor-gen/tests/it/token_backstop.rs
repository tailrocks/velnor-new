// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::release_token_pin::steps;
use crate::token_identity::mints_a_token;
use crate::token_shapes_real::every_rendering;

const REVOKE_RUNS: [&str; 2] = ["velnor-ci revoke-token", ". \"$VELNOR_EXEC\" revoke-token"];

fn backstops(step: &Value, token: &str) -> bool {
    step["if"] == format!("${{{{ always() && steps.{token}.outputs.token != '' }}}}")
        && step["run"].as_str().is_some_and(|run| REVOKE_RUNS.contains(&run))
        && step["env"]["VELNOR_APP_TOKEN"] == format!("${{{{ steps.{token}.outputs.token }}}}")
}

#[test]
fn every_minted_token_is_followed_by_a_revoke_token_step_whatever_consumes_it() -> TestResult {
    let mut checked = 0;
    for (label, rendered) in every_rendering()? {
        for (id, job) in rendered.workflow["jobs"].as_object().into_iter().flatten() {
            let list = steps(job);
            for (at, step) in list.iter().enumerate().filter(|(_, step)| mints_a_token(step)) {
                let token = step["id"].as_str().ok_or_else(|| format!("{label} {id}: a mint without an id"))?;
                assert!(
                    list[at + 1..].iter().any(|later| backstops(later, token)),
                    "{label} {id}: no revoke-token step follows the mint of {token}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 50, "{checked}");
    Ok(())
}
