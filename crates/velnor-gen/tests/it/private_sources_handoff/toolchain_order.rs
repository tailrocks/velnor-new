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

fn pinned(mut repo: RepoView) -> Result<RepoView, Box<dyn Error>> {
    let toolchain = RepoPath::new("rust-toolchain.toml")?;
    repo.tracked_paths.insert(toolchain.clone());
    repo.files.insert(toolchain, CHANNEL.as_bytes().to_vec());
    Ok(repo)
}

fn policy() -> Result<Value, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], Some(HANDOFF_SECTION.as_bytes()))?;
    let deny = RepoPath::new("deny.toml")?;
    repo.tracked_paths.insert(deny.clone());
    repo.files.insert(deny, Vec::new());
    repo.files
        .insert(RepoPath::new("mise.toml")?, DENY_MISE.as_bytes().to_vec());
    pin_helper(&mut repo, "0.1.126")?;
    Ok(document(&workflow(&pinned(repo)?)?)?)
}

fn generated_check() -> Result<Value, Box<dyn Error>> {
    let repo = locked(&format!("{HANDOFF_SECTION}{FROM_SOURCE}"), "0.1.126")?;
    Ok(document(&workflow(&pinned(repo)?)?)?)
}

fn is_mise(step: &Value) -> bool {
    step["uses"]
        .as_str()
        .is_some_and(|uses| uses.starts_with("jdx/mise-action"))
}

#[test]
fn the_toolchain_install_of_an_anonymous_fetch_comes_after_the_mise_step_in_every_job_with_private_sources()
-> TestResult {
    let mut pinned_jobs = 0;
    for (name, tree) in [
        ("policy", policy()?),
        ("generated-check", generated_check()?),
        ("rust roots", rust_roots()?),
    ] {
        for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
            let Some(fetch) = steps(job).iter().position(|step| {
                runs(step, "fetch --anonymous") && !step["env"]["RUSTUP_TOOLCHAIN"].is_null()
            }) else {
                continue;
            };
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
            assert!(mise < install && install < fetch, "{name} {id}");
            pinned_jobs += 1;
        }
    }
    assert!(pinned_jobs >= 3, "{pinned_jobs}");
    Ok(())
}

fn rust_roots() -> Result<Value, Box<dyn Error>> {
    let mut repo = crate::private_sources::private_repo(
        &["Cargo.toml", "tools/Cargo.toml"],
        HANDOFF_SECTION,
        "0.1.126",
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
