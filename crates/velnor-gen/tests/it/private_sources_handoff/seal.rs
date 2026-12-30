// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::hold::{BEFORE_HOLD, HOLD, producer_trees};
use super::{ASSET, HANDOFF_SECTION, PRODUCER, ci, image_with_assets, position, release, steps};
use crate::facts::{TestResult, path};
use crate::lint_lane::MISE;
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::private_repo;
use velnor_gen::GenerateError;
use velnor_rust::{CONFIG_PATH, DetectError, LintFault, Reason};

const RESULTS_URL: &str = "ACTIONS_RESULTS_URL";
const RUNTIME_TOKEN: &str = "ACTIONS_RUNTIME_TOKEN";

#[test]
fn the_seal_step_is_given_the_artifact_service_by_the_step_before_it() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let trees = [
        ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
        release(&config)?,
        image_with_assets()?,
    ];
    for tree in &trees {
        let producer = &tree["jobs"][PRODUCER];
        let seal = position(producer, "sources seal ")?;
        let export = &steps(producer)[seal - 1];
        assert!(
            export["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/github-script@")),
            "{export}"
        );
        assert_eq!(export["if"], steps(producer)[seal]["if"]);
        let script = export["with"]["script"].as_str().unwrap_or_default();
        assert!(script.contains(RESULTS_URL) && script.contains(RUNTIME_TOKEN), "{script}");
        for earlier in &steps(producer)[..seal - 1] {
            let text = earlier.to_string();
            assert!(!text.contains(RESULTS_URL) && !text.contains(RUNTIME_TOKEN), "{text}");
        }
    }
    Ok(())
}

#[test]
fn nothing_runs_after_the_seal_step_in_the_producer_job() -> TestResult {
    for (helper, holds) in [(BEFORE_HOLD, 0), (HOLD, 1)] {
        for (name, tree) in producer_trees(helper, "")? {
            let producer = &tree["jobs"][PRODUCER];
            let seal = position(producer, "sources seal ")?;
            let after = &steps(producer)[seal + 1..];
            assert_eq!(after.len(), holds, "{name} {helper}: {after:?}");
            for step in after {
                assert!(
                    step["uses"].is_null()
                        && step["run"].as_str().is_some_and(|run| {
                            run.starts_with(". \"$VELNOR_EXEC\" sources hold --recipients-env ")
                                || run.starts_with("velnor-ci sources hold --recipients-env ")
                        }),
                    "{name}: {step}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_hand_off_repository_that_lints_with_jactionlint_needs_a_pinned_node_before_the_first_render()
-> TestResult {
    let config = format!("{HANDOFF_SECTION}[[lint]]\nkind = 'jactionlint'\n");
    let mut repo = private_repo(&["Cargo.toml"], &config, "0.1.126")?;
    repo.files
        .insert(path("Cargo.lock")?, GIT_LOCK.as_bytes().to_vec());
    repo.files
        .insert(path("mise.toml")?, MISE.as_bytes().to_vec());
    let refusal = *workflow(&repo)
        .err()
        .ok_or("accepted")?
        .downcast::<GenerateError>()
        .map_err(|_| "not a generate error")?;
    assert_eq!(
        refusal,
        GenerateError::Detect(DetectError::Invalid {
            path: CONFIG_PATH,
            reason: Reason::Lint(LintFault::NodeRequired),
        })
    );
    let pinned = MISE.replace("jactionlint = ", "node = \"24.11.0\"\njactionlint = ");
    repo.files.insert(path("mise.toml")?, pinned.into_bytes());
    workflow(&repo)?;
    Ok(())
}
