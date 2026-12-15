// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_test_support::gh_expr::{Value as Expression, evaluate};

use crate::facts::{TestResult, path};
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{SECTION, jobs, private_repo};
use crate::private_sources_handoff::HANDOFF_SECTION;

const ASSET: &str = "[[release_assets]]\nrepo = 'acme/fixtures'\ntag = 'fixtures-2026.11.1'\nasset = 'dataset.tar.zst'\nsha256 = '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'\ndest = 'tests/fixtures/dataset'\n";
const RESTORE_IF: &str = "${{ steps.private_repo.outputs.private == 'true' }}";
const CHECK_IF: &str = "${{ github.event_name == 'merge_group' && (steps.release-asset-0.outputs.cache-hit != 'true') }}";
const TOKEN_IF: &str = "${{ (steps.release-asset-0.outputs.cache-hit != 'true') && ((github.event_name == 'merge_group' && steps.release-assets-check.outputs.allowed == 'true') || (github.event_name != 'merge_group' && (github.event_name != 'pull_request' || (github.event.pull_request.head.repo.full_name == github.repository && !endsWith(github.actor, '[bot]') && !endsWith(github.event.pull_request.user.login, '[bot]'))))) }}";

fn asset_jobs(helper: &str, git_lock: bool) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let mut repo = private_repo(
        &["Cargo.toml", "tools/Cargo.toml"],
        &format!("{HANDOFF_SECTION}{ASSET}"),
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

fn runs(step: &Value, hit: bool, token: bool) -> Result<bool, String> {
    Ok(evaluate(condition(step), &|name| {
        match name {
            "steps.release-asset-0.outputs.cache-hit" => Ok(Expression::Str(
                if hit { "true" } else { "false" }.to_owned(),
            )),
            "steps.release-assets-token.outputs.token" => Ok(Expression::Str(
                if token { "token" } else { "" }.to_owned(),
            )),
            _ => Ok(Expression::Null),
        }
    })?
    .truthy())
}

#[test]
fn a_release_asset_is_cached_only_in_a_private_repository() -> TestResult {
    for (helper, git_lock) in [("0.1.135", false), ("0.1.135", true)] {
        let asset_jobs = asset_jobs(helper, git_lock)?;
        assert_eq!(asset_jobs.len(), 1, "{helper}: {} jobs", asset_jobs.len());
        for job in &asset_jobs {
            let steps = steps_of(job);
            let privacy: Vec<usize> = (0..steps.len())
                .filter(|at| steps[*at]["id"] == "private_repo")
                .collect();
            let [privacy] = privacy[..] else {
                return Err(format!("{helper}: not one privacy step: {job}").into());
            };
            let restore = index(steps, |s| s["id"] == "release-asset-0").ok_or("no restore")?;
            let saves: Vec<usize> = (0..steps.len())
                .filter(|at| {
                    steps[*at]["name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with("Save the verified release asset "))
                })
                .collect();
            assert!(!saves.is_empty(), "{helper}: no release asset saves in {job}");
            for save in saves {
                let recheck = save.checked_sub(1).ok_or("no recheck before save")?;
                let recheck_id = steps[recheck]["id"].as_str().ok_or("recheck id missing")?;
                assert!(
                    matches!(
                        steps[recheck]["run"].as_str(),
                        Some(
                            "velnor-ci cache private-recheck --fail-unavailable"
                                | ". \"$VELNOR_EXEC\" cache private-recheck --fail-unavailable"
                        )
                    ),
                    "{helper}: {}",
                    steps[recheck]["run"]
                );
                assert_eq!(steps[recheck]["env"]["VELNOR_API_URL"], "${{ github.api_url }}");
                assert!(steps[recheck]["env"]["GITHUB_TOKEN"].is_null());
                assert!(condition(&steps[save]).contains(&format!(
                    "steps.{recheck_id}.outputs.not_public == 'true'"
                )));
                assert!(condition(&steps[save])
                    .contains("steps.private_repo.outputs.private == 'true'"));
                assert!(condition(&steps[save]).contains("outputs.cache-hit != 'true'"));
                assert!(condition(&steps[save]).contains("steps.release-assets-fetch.outcome == 'success'"));
            }
            let token = index(steps, |s| s["id"] == "release-assets-token").ok_or("no token")?;
            assert!(privacy < restore, "{helper}: {job}");
            assert_eq!(condition(&steps[restore]), RESTORE_IF, "{helper}");
            let check = index(steps, |s| s["id"] == "release-assets-check").ok_or("no check")?;
            assert_eq!(condition(&steps[check]), CHECK_IF, "{helper}");
            assert_eq!(condition(&steps[token]), TOKEN_IF, "{helper}");
        }
    }
    Ok(())
}

#[test]
fn a_cache_miss_fetches_with_a_token_and_only_all_cached_assets_need_no_token() -> TestResult {
    for job in asset_jobs("0.1.135", false)? {
        let steps = steps_of(&job);
        let fetch = index(steps, |step| step["id"] == "release-assets-fetch").ok_or("no fetch")?;
        let twin = index(steps, |step| {
            step["name"] == "Check the cached release assets without a token"
        })
        .ok_or("no no-token twin")?;
        let revokes: Vec<usize> = (0..steps.len())
            .filter(|at| {
                steps[*at]["run"]
                    .as_str()
                    .is_some_and(|run| run.ends_with("revoke-token"))
                    && steps[*at]["env"]["VELNOR_APP_TOKEN"]
                        == "${{ steps.release-assets-token.outputs.token }}"
            })
            .collect();
        assert_eq!(revokes.len(), 1, "{steps:?}");
        assert!(fetch < revokes[0] && revokes[0] < twin, "{steps:?}");
        for (hit, token, expected) in [
            (false, true, [true, false, true]),
            (false, false, [false, false, false]),
            (true, false, [false, true, false]),
            (true, true, [true, false, true]),
        ] {
            let actual = [
                runs(&steps[fetch], hit, token)?,
                runs(&steps[twin], hit, token)?,
                runs(&steps[revokes[0]], hit, token)?,
            ];
            assert_eq!(actual, expected, "cache-hit={hit}, token={token}");
        }
    }
    Ok(())
}

const SAVE_NAME: &str = "Save the verified release asset ";

fn plain_asset_jobs(helper: &str) -> Result<Vec<Value>, Box<dyn std::error::Error>> {
    let repo = private_repo(&["Cargo.toml"], &format!("{SECTION}{ASSET}"), helper)?;
    Ok(jobs(&workflow(&repo)?)?
        .into_iter()
        .filter(|job| steps_of(job).iter().any(|s| s["id"] == "release-assets-token"))
        .collect())
}

#[test]
fn a_release_asset_without_the_hand_off_is_fetched_but_never_saved_below_the_recheck_floor()
-> TestResult {
    for helper in ["0.1.112", "0.1.125"] {
        assert_no_private_cache_save(&workflow(&private_repo(&["Cargo.toml"], &format!("{SECTION}{ASSET}"), helper)?)?, helper)?;
        let asset_jobs = plain_asset_jobs(helper)?;
        assert!(!asset_jobs.is_empty(), "{helper}: no job fetches the asset");
        for job in &asset_jobs {
            let steps = steps_of(job);
            assert!(
                index(steps, |s| s["id"] == "release-assets-fetch").is_some(),
                "{helper}: the asset is not fetched"
            );
            assert!(
                steps.iter().all(|s| !s["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with(SAVE_NAME))),
                "{helper}: a private release asset is saved with no recheck: {job}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_hand_off_pinned_below_the_private_save_floor_is_accepted_without_saves() -> TestResult {
    let repo = private_repo(
        &["Cargo.toml", "tools/Cargo.toml"],
        &format!("{HANDOFF_SECTION}{ASSET}"),
        "0.1.128",
    )?;
    let text = workflow(&repo)?;
    assert_no_private_cache_save(&text, "0.1.128")?;
    for job in jobs(&text)? {
        assert!(
            steps_of(&job).iter().all(|step| !step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with(SAVE_NAME))),
            "a private release asset is saved with no recheck: {job}"
        );
    }
    Ok(())
}

fn assert_no_private_cache_save(
    text: &str,
    helper: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    for job in jobs(text)? {
        for step in steps_of(&job) {
            let saves = step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/cache/save"));
            if !saves {
                continue;
            }
            let key = step["with"]["key"].as_str().unwrap_or_default();
            assert!(!key.contains("velnor-private"), "{helper}: private key: {step}");
            assert!(
                !condition(step).contains("private_repo.outputs.private"),
                "{helper}: private condition: {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_public_sources_only_config_saves_no_private_cache_below_the_recheck_floor() -> TestResult {
    for helper in ["0.1.112", "0.1.125"] {
        let view = crate::public_sources::locked(
            &crate::public_sources::pinned_source(),
            crate::public_sources::DECLARED,
            helper,
        )?;
        assert_no_private_cache_save(&workflow(&view)?, helper)?;
    }
    Ok(())
}
