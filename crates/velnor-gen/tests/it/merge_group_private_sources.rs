// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value as Json;
use velnor_model::RepoPath;

use crate::facts::TestResult;
use crate::pipeline::workflow;
use crate::pr_ci_sim::{other, pull, simulate_chain, state};
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::private_repo;
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::yaml_tree::document;

const PRODUCER: &str = "private-sources";
const PLAN: &str = "rust-plan";
const LOOKUP: &str = "rust-merge-group";
const ROOTS: [&str; 3] = ["Cargo.toml", "tools/a/Cargo.toml", "tools/b/Cargo.toml"];
const GROUP: &str = "[[workspace_groups]]\nname = \"tools\"\nroots = [\"tools/a\", \"tools/b\"]\n";
const SHAPES: [&str; 3] = ["one-job", "lint-test", "groups"];

fn tree(shape: &str) -> Result<Json, Box<dyn Error>> {
    let group = if shape == "groups" { "" } else { GROUP };
    let config = format!(
        "shape = '{shape}'\n{group}{HANDOFF_SECTION}[ci]\nskip_push_after_merge_group = true\n"
    );
    let mut repo = private_repo(&ROOTS, &config, "0.1.129")?;
    for root in ROOTS {
        let lock = RepoPath::new(root)?.sibling(&RepoPath::new("Cargo.lock")?);
        repo.files.insert(lock, GIT_LOCK.as_bytes().to_vec());
    }
    Ok(document(&workflow(&repo)?)?)
}

fn needs(tree: &Json, id: &str) -> Vec<String> {
    crate::pr_ci_sim::strings(tree.pointer(&format!("/jobs/{id}/needs")))
}

#[test]
fn the_private_sources_job_runs_when_the_lookup_is_skipped_and_waits_for_the_plan() -> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        assert!(needs(&tree, PLAN).contains(&LOOKUP.to_owned()), "{shape}");
        assert!(needs(&tree, PRODUCER).contains(&PLAN.to_owned()), "{shape}");
        let condition = tree
            .pointer(&format!("/jobs/{PRODUCER}/if"))
            .and_then(Json::as_str)
            .ok_or("no producer condition")?;
        assert!(condition.contains("!cancelled()"), "{shape}: {condition}");
        assert!(
            condition.contains(&format!("needs.{PLAN}.result == 'success'")),
            "{shape}: {condition}"
        );
        for event in [
            pull(false, &[]),
            other("merge_group", "refs/heads/gh-readonly-queue/main/pr-7"),
        ] {
            let results = simulate_chain(&tree, &event, &[], true)?;
            assert_eq!(state(&results, LOOKUP), "skipped", "{shape} {}", event.name);
            assert_eq!(state(&results, PLAN), "success", "{shape} {}", event.name);
            assert_eq!(
                state(&results, PRODUCER),
                "success",
                "{shape} {}: {results:?}",
                event.name
            );
        }
    }
    Ok(())
}

#[test]
fn a_failed_plan_job_still_skips_the_private_sources_job() -> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        let results = simulate_chain(&tree, &pull(false, &[]), &[PLAN], true)?;
        assert_eq!(state(&results, PLAN), "failure", "{shape}");
        assert_eq!(state(&results, PRODUCER), "skipped", "{shape}");
    }
    Ok(())
}
