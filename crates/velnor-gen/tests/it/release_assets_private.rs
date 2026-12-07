// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::{TestResult, path};
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{SECTION, jobs, private_repo};

const ASSET: &str = "[[release_assets]]\nrepo = 'acme/fixtures'\ntag = 'fixtures-2026.11.1'\nasset = 'dataset.tar.zst'\nsha256 = '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'\ndest = 'tests/fixtures/dataset'\n";
const RESTORE_IF: &str = "${{ steps.private_repo.outputs.private == 'true' }}";
const SAVE_IF: &str = "${{ steps.private_repo.outputs.private == 'true' && steps.release-asset-0.outputs.cache-hit != 'true' && steps.release-assets-fetch.outcome == 'success' }}";
const CHECK_IF: &str = "${{ github.event_name == 'merge_group' && (steps.release-asset-0.outputs.cache-hit != 'true') }}";
const TOKEN_IF: &str = "${{ (steps.release-asset-0.outputs.cache-hit != 'true') && ((github.event_name == 'merge_group' && steps.release-assets-check.outputs.allowed == 'true') || (github.event_name != 'merge_group' && (github.event_name != 'pull_request' || (github.event.pull_request.head.repo.full_name == github.repository && !endsWith(github.actor, '[bot]') && !endsWith(github.event.pull_request.user.login, '[bot]'))))) }}";

fn asset_jobs(helper: &str, git_lock: bool) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let mut repo = private_repo(
        &["Cargo.toml", "tools/Cargo.toml"],
        &format!("{SECTION}{ASSET}"),
        helper,
    )?;
    if git_lock {
        for lock in ["Cargo.lock", "tools/Cargo.lock"] {
            repo.files.insert(path(lock)?, GIT_LOCK.as_bytes().to_vec());
        }
    }
    Ok(jobs(&workflow(&repo)?)?
        .into_iter()
        .filter(|job| steps_of(job).iter().any(|s| s["id"] == "release-assets-token"))
        .collect())
}

fn steps_of(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

fn index(steps: &[Value], matches: impl Fn(&Value) -> bool) -> Option<usize> {
    steps.iter().position(matches)
}

fn condition(step: &Value) -> &str {
    step["if"].as_str().unwrap_or_default()
}

#[test]
fn a_release_asset_is_cached_only_in_a_private_repository() -> TestResult {
    for (helper, git_lock) in [("0.1.112", false), ("0.1.112", true), ("0.1.113", false)] {
        let asset_jobs = asset_jobs(helper, git_lock)?;
        assert!(asset_jobs.len() >= 2, "{helper}: {} jobs", asset_jobs.len());
        for job in &asset_jobs {
            let steps = steps_of(job);
            let privacy: Vec<usize> = (0..steps.len())
                .filter(|at| steps[*at]["id"] == "private_repo")
                .collect();
            let [privacy] = privacy[..] else {
                return Err(format!("{helper}: not one privacy step: {job}").into());
            };
            let restore = index(steps, |s| s["id"] == "release-asset-0").ok_or("no restore")?;
            let save = index(steps, |s| {
                s["name"] == "Save the verified release asset dataset.tar.zst"
            })
            .ok_or("no save")?;
            let token = index(steps, |s| s["id"] == "release-assets-token").ok_or("no token")?;
            assert!(privacy < restore, "{helper}: {job}");
            assert_eq!(condition(&steps[restore]), RESTORE_IF, "{helper}");
            assert_eq!(condition(&steps[save]), SAVE_IF, "{helper}");
            let check = index(steps, |s| s["id"] == "release-assets-check").ok_or("no check")?;
            assert_eq!(condition(&steps[check]), CHECK_IF, "{helper}");
            assert_eq!(condition(&steps[token]), TOKEN_IF, "{helper}");
        }
    }
    Ok(())
}
