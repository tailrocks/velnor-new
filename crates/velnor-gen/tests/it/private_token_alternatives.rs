// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;

use crate::facts::TestResult;
use crate::private_fill_roots::{
    FETCH, PULL_REQUEST, every_root_on_a_saving_run, lanes, own_roots, quoted_roots,
};

#[test]
fn quoted_fetch_alternatives_keep_their_predicates_and_share_one_final_revoke() -> TestResult {
    let layout = quoted_roots();
    own_roots(&layout, PULL_REQUEST)?;
    every_root_on_a_saving_run(&layout)?;
    for steps in lanes(&layout)? {
        let fetches: Vec<&Json> = steps
            .iter()
            .filter(|step| {
                step["run"].as_str().is_some_and(|line| line.contains(FETCH))
                    && step["env"].get("VELNOR_PRIVATE_TOKEN").is_some()
            })
            .collect();
        assert_eq!(fetches.len(), 2, "{steps:?}");
        let guards: Vec<&str> = fetches
            .iter()
            .map(|step| step["if"].as_str().unwrap_or_default())
            .collect();
        assert_ne!(guards[0], guards[1], "{guards:?}");
        for guard in guards {
            assert!(guard.contains("always()"), "{guard}");
            assert!(guard.contains("github.event.repository.default_branch"), "{guard}");
            assert!(guard.contains("steps.private-token.outputs.token != ''"), "{guard}");
        }
        let revokes: Vec<usize> = steps
            .iter()
            .enumerate()
            .filter_map(|(index, step)| {
                step["run"]
                    .as_str()
                    .is_some_and(|line| line.ends_with("revoke-token"))
                    .then_some(index)
            })
            .collect();
        assert_eq!(revokes.len(), 1, "{steps:?}");
        let last_fetch = steps
            .iter()
            .enumerate()
            .rfind(|(_, step)| {
                step["run"].as_str().is_some_and(|line| line.contains(FETCH))
                    && step["env"].get("VELNOR_PRIVATE_TOKEN").is_some()
            })
            .map(|(index, _)| index)
            .ok_or("no credentialed fetch")?;
        assert!(revokes[0] > last_fetch, "{steps:?}");
        assert_eq!(
            steps[revokes[0]]["if"].as_str(),
            Some("${{ always() && steps.private-token.outputs.token != '' }}")
        );
    }
    Ok(())
}
