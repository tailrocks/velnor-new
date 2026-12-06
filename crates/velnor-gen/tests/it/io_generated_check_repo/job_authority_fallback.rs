// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{JOB_AUTHORITY_INVENTORY_PATH, ReleaseRunners, RepoPath, RunnerArch};
use velnor_render::DELTA_CLEANUP_PATH;
use velnor_rust::sha256_hex;

use super::job_authority_inventory::{CI, enabled_at, generated, inventory, job_keys};
use super::job_authority_routed::{
    COVERED, HELPER, HOSTED, MAC, ROUTED, cells, declared, jobs_of, public_view, route,
    routed_view, rust_ci, without_authority,
};
use crate::facts::TestResult;
use crate::trusted_events::REPOSITORY;

const OTHER: &str = ReleaseRunners::BelowHelperGate.build(RunnerArch::X64);
const OLD_FENCE: &str = "(!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository)";

fn old_fence(runner: &str) -> String {
    format!("${{{{ {OLD_FENCE} && '{runner}' || 'ubuntu-26.04' }}}}")
}

#[test]
fn inventory_lists_exactly_the_jobs_the_fence_routes_to_the_self_hosted_runner() -> TestResult {
    let (files, notes) = generated(&public_view()?)?;
    let inventory = inventory(&files)?;
    let push = &cells()[3].1;
    for (path, kept, left_out) in [
        (CI, &["rust"][..], &["rust-trim", "ci-run-label"][..]),
        (ROUTED, &["plain"][..], &["writer", "gated", "docker"][..]),
    ] {
        let jobs = jobs_of(&files, path)?;
        let mut routed = BTreeSet::new();
        for (id, job) in &jobs {
            if route(job, push)? == MAC {
                routed.insert(id.as_str());
            }
        }
        let listed: BTreeSet<&str> = job_keys(&inventory, path).into_iter().collect();
        assert_eq!(listed, routed, "{path}");
        for id in kept {
            assert!(listed.contains(id), "{path}: {id} is not listed");
        }
        for id in left_out {
            assert!(!listed.contains(id), "{path}: {id} is listed");
            assert!(
                notes
                    .iter()
                    .any(|note| note.contains(&format!("job {id} is left out"))),
                "{path} {id}: {notes:?}"
            );
        }
        for entry in inventory["workflows"].as_array().ok_or("workflows")? {
            if entry["path"] != path {
                continue;
            }
            let text = files.get(&RepoPath::new(path)?).ok_or("no file")?;
            assert_eq!(
                entry["content_sha256"],
                sha256_hex(text.as_bytes()),
                "{path}"
            );
            for job in entry["jobs"].as_array().ok_or("jobs")? {
                let events: BTreeSet<&str> = job["contexts"]
                    .as_array()
                    .ok_or("contexts")?
                    .iter()
                    .filter_map(|context| context["event"].as_str())
                    .collect();
                for (label, event, _) in cells() {
                    let admitted = events.contains(event.name)
                        && (event.name != "pull_request"
                            || event.head_repository == Some(REPOSITORY));
                    let key = job["job_key"].as_str().ok_or("key")?;
                    assert_eq!(
                        admitted,
                        route(&jobs[key], &event)? == MAC,
                        "{path} job {key} on {label}"
                    );
                }
            }
        }
    }
    let hosted = enabled_at(
        HELPER,
        "runner = 'ubuntu-26.04'\nhosted = true\npr_ci = 'label'\n\n[ci]\nroute_by_job_authority = true\n",
        Some(&declared("routed", HOSTED, true, true)),
        &[CI, ROUTED],
    )?;
    let (with, _) = generated(&hosted)?;
    let (without, _) = generated(&without_authority(&hosted))?;
    for (path, text) in &without {
        assert_eq!(with.get(path), Some(text), "{path}");
    }
    let inventory = self::inventory(&with)?;
    for path in [CI, ROUTED] {
        assert!(job_keys(&inventory, path).is_empty(), "{path}");
    }
    Ok(())
}

fn trim_label(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("    runs-on: "))
}

#[test]
fn publication_jobs_and_the_cache_cleanup_workflow_run_on_a_plain_hosted_label() -> TestResult {
    let view = routed_view()?;
    let (files, _) = generated(&view)?;
    let cleanup = files
        .get(&DELTA_CLEANUP_PATH)
        .ok_or("no cache cleanup workflow")?;
    assert_eq!(trim_label(cleanup), Some(HOSTED), "{cleanup}");
    assert!(cleanup.contains("workflow_run"), "{cleanup}");
    let ci = jobs_of(&files, CI)?;
    assert_eq!(ci["rust-trim"]["runs-on"].as_str(), Some(HOSTED));
    let other = enabled_at(
        HELPER,
        &rust_ci(&format!("fork_runner = '{OTHER}'\n"), true),
        None,
        &[CI],
    )?;
    let (files, _) = generated(&other)?;
    let cleanup = files
        .get(&DELTA_CLEANUP_PATH)
        .ok_or("no cache cleanup workflow")?;
    assert_eq!(trim_label(cleanup), Some(OTHER), "{cleanup}");
    let ci = jobs_of(&files, CI)?;
    assert_eq!(ci["rust-trim"]["runs-on"].as_str(), Some(OTHER));
    let (files, _) = generated(&without_authority(&view))?;
    let cleanup = files
        .get(&DELTA_CLEANUP_PATH)
        .ok_or("no cache cleanup workflow")?;
    assert_eq!(trim_label(cleanup), Some(MAC), "{cleanup}");
    Ok(())
}

#[test]
fn byte_identical_without_a_job_authority_file() -> TestResult {
    let (files, _) = generated(&without_authority(&routed_view()?))?;
    let ci = jobs_of(&files, CI)?;
    assert!(ci.contains_key("rust-trim"));
    for (id, job) in &ci {
        assert_eq!(
            job["runs-on"].as_str(),
            Some(old_fence(MAC).as_str()),
            "{id}"
        );
    }
    let cleanup = files
        .get(&DELTA_CLEANUP_PATH)
        .ok_or("no cache cleanup workflow")?;
    assert_eq!(trim_label(cleanup), Some(MAC), "{cleanup}");
    for step in ci["rust-trim"]["steps"].as_array().ok_or("steps")? {
        let condition = step["if"].as_str().unwrap_or("");
        assert!(!condition.contains("== 'merge_group'"), "{condition}");
    }
    Ok(())
}

fn without_inventory(
    files: std::collections::BTreeMap<RepoPath, String>,
) -> std::collections::BTreeMap<RepoPath, String> {
    let mut files = files;
    files.remove(&JOB_AUTHORITY_INVENTORY_PATH);
    files
}

fn covered_view(
    extra: &str,
    opt_in: bool,
) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    enabled_at(
        HELPER,
        &rust_ci("", opt_in),
        Some(&format!(
            "{}\n{extra}",
            declared("covered", MAC, false, false)
        )),
        &[COVERED],
    )
}

#[test]
fn byte_identical_when_the_admitted_events_cover_every_trigger() -> TestResult {
    let view = covered_view("", true)?;
    let (with, _) = generated(&view)?;
    let (without, _) = generated(&without_authority(&view))?;
    assert_eq!(without_inventory(with.clone()), without);
    let covered = jobs_of(&with, COVERED)?;
    for (id, job) in &covered {
        let want = if id == "docker" {
            HOSTED.to_owned()
        } else {
            old_fence(MAC)
        };
        assert_eq!(job["runs-on"].as_str(), Some(want.as_str()), "{id}");
    }
    let inventory = inventory(&with)?;
    assert_eq!(job_keys(&inventory, COVERED), ["plain"]);
    Ok(())
}

#[test]
fn byte_identical_for_a_workflow_the_job_authority_file_does_not_list() -> TestResult {
    let extra = declared("routed", MAC, false, true);
    let (with, _) = generated(&covered_view(&extra, true)?)?;
    let (off, _) = generated(&covered_view(&extra, false)?)?;
    for path in [CI, ROUTED, DELTA_CLEANUP_PATH.as_str()] {
        let path = RepoPath::new(path)?;
        assert_eq!(with.get(&path), off.get(&path), "{path}");
        assert!(with.contains_key(&path), "{path}");
    }
    for path in [CI, ROUTED] {
        for (id, job) in jobs_of(&with, path)? {
            let label = job["runs-on"].as_str().unwrap_or("");
            assert!(!label.contains("merge_group"), "{path} job {id}: {label}");
        }
    }
    Ok(())
}

#[test]
fn byte_identical_unless_the_repository_opts_in_to_routing() -> TestResult {
    let view = enabled_at(
        HELPER,
        &rust_ci("", false),
        Some(&declared("routed", MAC, false, true)),
        &[CI, ROUTED],
    )?;
    let (with, notes) = generated(&view)?;
    let (without, _) = generated(&without_authority(&view))?;
    assert_eq!(without_inventory(with.clone()), without);
    for (id, job) in jobs_of(&with, CI)? {
        assert_eq!(
            job["runs-on"].as_str(),
            Some(old_fence(MAC).as_str()),
            "{id}"
        );
    }
    let inventory = inventory(&with)?;
    let kept: BTreeSet<&str> = job_keys(&inventory, ROUTED).into_iter().collect();
    assert_eq!(kept, BTreeSet::from(["plain", "docker"]));
    assert!(
        !notes
            .iter()
            .any(|note| note.contains("GitHub-hosted label")),
        "{notes:?}"
    );
    Ok(())
}
