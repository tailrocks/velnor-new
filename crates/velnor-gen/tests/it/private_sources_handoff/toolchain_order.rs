// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_model::{RepoPath, RepoView};

use super::{HANDOFF_SECTION, runs, steps};
use crate::events::DENY_MISE;
use crate::facts::TestResult;
use crate::generated_check_source::{FROM_SOURCE, locked};
use crate::pipeline::{pin_helper, view, workflow};
use crate::yaml_tree::document;

const CHANNEL: &str = "[toolchain]\nchannel = \"1.99.1\"\n";
const PINNING: &str = "0.1.130";
const BEFORE_PINNING: &str = "0.1.126";

fn pinned(mut repo: RepoView) -> Result<RepoView, Box<dyn Error>> {
    let toolchain = RepoPath::new("rust-toolchain.toml")?;
    repo.tracked_paths.insert(toolchain.clone());
    repo.files.insert(toolchain, CHANNEL.as_bytes().to_vec());
    Ok(repo)
}

fn policy(helper: &str) -> Result<Value, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], Some(HANDOFF_SECTION.as_bytes()))?;
    let deny = RepoPath::new("deny.toml")?;
    repo.tracked_paths.insert(deny.clone());
    repo.files.insert(deny, Vec::new());
    repo.files
        .insert(RepoPath::new("mise.toml")?, DENY_MISE.as_bytes().to_vec());
    pin_helper(&mut repo, helper)?;
    Ok(document(&workflow(&pinned(repo)?)?)?)
}

fn generated_check(helper: &str) -> Result<Value, Box<dyn Error>> {
    let repo = locked(&format!("{HANDOFF_SECTION}{FROM_SOURCE}"), helper)?;
    Ok(document(&workflow(&pinned(repo)?)?)?)
}

fn rust_roots(helper: &str) -> Result<Value, Box<dyn Error>> {
    let mut repo = crate::private_sources::private_repo(
        &["Cargo.toml", "tools/Cargo.toml"],
        HANDOFF_SECTION,
        helper,
    )?;
    for root in ["Cargo.toml", "tools/Cargo.toml"] {
        let lock = RepoPath::new(root)?.sibling(&RepoPath::new("Cargo.lock")?);
        repo.files.insert(
            lock,
            crate::private_base_caches::GIT_LOCK.as_bytes().to_vec(),
        );
    }
    Ok(document(&workflow(&pinned(repo)?)?)?)
}

fn trees(helper: &str) -> Result<[(&'static str, Value); 3], Box<dyn Error>> {
    Ok([
        ("policy", policy(helper)?),
        ("generated-check", generated_check(helper)?),
        ("rust roots", rust_roots(helper)?),
    ])
}

fn minimum(category: &str) -> usize {
    if category == "rust roots" { 2 } else { 1 }
}

fn is_mise(step: &Value) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|uses| uses.starts_with("jdx/mise-action"))
}

fn in_tools_block(step: &Value) -> bool {
    is_mise(step)
        || step["name"] == "Add Rust components"
        || step["id"]
            .as_str()
            .is_some_and(|id| id.starts_with("tools") || id.starts_with("save_tools"))
}

fn anonymous_fetches(job: &Value) -> impl Iterator<Item = usize> + '_ {
    steps(job)
        .iter()
        .enumerate()
        .filter(|(_, step)| runs(step, "fetch --anonymous"))
        .map(|(index, _)| index)
}

#[test]
fn the_pinned_anonymous_fetch_follows_the_whole_tools_block_in_every_job_with_private_sources()
-> TestResult {
    for (name, tree) in trees(PINNING)? {
        let mut pinned_jobs = 0;
        for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
            for fetch in anonymous_fetches(job) {
                if steps(job)[fetch]["env"]["RUSTUP_TOOLCHAIN"].is_null() {
                    continue;
                }
                let install = steps(job)
                    .iter()
                    .position(|step| runs(step, "rustup toolchain install"))
                    .ok_or_else(|| {
                        format!("{name} {id}: the fetch names a toolchain nobody installs")
                    })?;
                let mise = steps(job)
                    .iter()
                    .position(is_mise)
                    .ok_or_else(|| format!("{name} {id}: no mise step"))?;
                let last_tool = steps(job)
                    .iter()
                    .rposition(|step| in_tools_block(step) && !runs(step, "fetch --anonymous"))
                    .ok_or_else(|| format!("{name} {id}: no tools block"))?;
                assert!(mise < install && install < fetch, "{name} {id}");
                assert!(
                    last_tool < install,
                    "{name} {id}: a tools step follows the install"
                );
                pinned_jobs += 1;
            }
        }
        assert!(pinned_jobs >= minimum(name), "{name}: {pinned_jobs}");
    }
    Ok(())
}

#[test]
fn a_helper_that_cannot_honor_a_pin_fetches_unpinned_right_after_open_and_before_mise() -> TestResult
{
    for (name, tree) in trees(BEFORE_PINNING)? {
        let mut fetched = 0;
        for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
            for fetch in anonymous_fetches(job) {
                assert!(
                    steps(job)
                        .iter()
                        .all(|step| !runs(step, "rustup toolchain install")),
                    "{name} {id}"
                );
                assert!(
                    steps(job)[fetch]["env"]["RUSTUP_TOOLCHAIN"].is_null(),
                    "{name} {id}"
                );
                let open = steps(job)
                    .iter()
                    .position(|step| runs(step, "sources open"))
                    .ok_or_else(|| format!("{name} {id}: no open"))?;
                let mise = steps(job)
                    .iter()
                    .position(is_mise)
                    .ok_or_else(|| format!("{name} {id}: no mise step"))?;
                assert!(open < fetch && fetch < mise, "{name} {id}");
                fetched += 1;
            }
        }
        assert!(fetched >= minimum(name), "{name}: {fetched}");
    }
    Ok(())
}
