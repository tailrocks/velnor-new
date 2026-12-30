// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::Value;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoView};
use velnor_render::Rule;
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::release_family_fixture::{TOOLS_LIKE, family_view};
use crate::release_fixture::{APP, APP_MINT_FLOOR, LOCK, RELEASE_HELPER_FLOOR, TOOLS, release_view};
use crate::release_unguarded::expected_release;

const KEY: &str = "${{ secrets.RELEASE_APP_PRIVATE_KEY }}";
const TOKEN: &str = "${{ steps.app.outputs.token }}";
const EVERY_SITE: &str =
    "roots = [\".\", \"tools\"]\npr_only_checks = [\"DCO\"]\n[[binaries]]\npackage = \"app\"\n";

type Mints = BTreeMap<String, (Value, Vec<Value>)>;

fn views(helper: &str) -> Result<Vec<RepoView>, Box<dyn Error>> {
    let mut every_site = release_view(&[APP, TOOLS], Some(EVERY_SITE))?;
    every_site
        .files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
    Ok(vec![every_site, family_view(helper, TOOLS_LIKE, false)?])
}

fn workflows(helper: &str) -> Result<Vec<String>, Box<dyn Error>> {
    views(helper)?
        .iter()
        .map(|view| {
            expected_release(view)?
                .remove(&RELEASE_WORKFLOW_PATH)
                .ok_or_else(|| "no release.yml".into())
        })
        .collect()
}

fn mints(helper: &str) -> Result<Mints, Box<dyn Error>> {
    let mut found = Mints::new();
    for (index, text) in workflows(helper)?.iter().enumerate() {
        let document = crate::yaml_tree::document(text)?;
        for (id, job) in document["jobs"].as_object().ok_or("no jobs")? {
            let steps = job["steps"].as_array().ok_or("a job without steps")?;
            let holders: Vec<&Value> = steps
                .iter()
                .filter(|step| step.to_string().contains(KEY))
                .collect();
            if let [holder] = holders[..] {
                found.insert(format!("{index}/{id}"), (holder.clone(), steps.clone()));
            } else {
                assert!(holders.is_empty(), "{id}: {holders:?}");
            }
        }
    }
    Ok(found)
}

fn runs_release_plz(step: &Value) -> bool {
    step["run"]
        .as_str()
        .is_some_and(|run| run.starts_with("\"$RUNNER_TEMP/release-plz\" "))
}

#[test]
fn a_release_below_helper_0_1_114_is_refused_because_the_release_app_key_would_reach_an_action()
-> TestResult {
    for view in views("0.1.113")? {
        match expected_release(&view) {
            Err(GenerateError::Rules(violations)) => assert!(
                violations
                    .iter()
                    .any(|violation| matches!(&violation.rule, Rule::ReleaseAppKeyHelperTooOld(_))),
                "{violations:?}"
            ),
            other => return Err(format!("helper 0.1.113 was not refused: {other:?}").into()),
        }
    }
    assert!(views(APP_MINT_FLOOR)?.iter().all(|view| expected_release(view).is_ok()));
    Ok(())
}

#[test]
fn from_helper_0_1_114_the_release_app_key_reaches_only_a_helper_mint_that_every_job_revokes()
-> TestResult {
    let helpers = mints(RELEASE_HELPER_FLOOR)?;
    assert_eq!(
        helpers.keys().collect::<Vec<_>>(),
        [
            "0/finalize",
            "0/gate",
            "0/release-pr",
            "0/tag",
            "1/family",
            "1/release-pr",
            "1/tag"
        ]
    );
    for (job, (mint, steps)) in &helpers {
        assert!(
            mint["uses"].is_null() && mint["with"].is_null(),
            "{job}: {mint}"
        );
        let run = mint["run"].as_str().unwrap_or_default();
        assert!(
            run.starts_with("velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPOSITORY\" "),
            "{job}: {run}"
        );
        assert!(!run.contains("secrets."), "{job}: {run}");
        assert!(run.contains(" --permission="), "{job}: {run}");
        assert_eq!(mint["env"]["VELNOR_APP_PRIVATE_KEY"], KEY, "{job}");
        assert_eq!(
            mint["env"]["VELNOR_APP_CLIENT_ID"],
            "${{ secrets.RELEASE_APP_ID }}"
        );
        assert_eq!(mint["env"]["OWNER"], "${{ github.repository_owner }}");
        assert_eq!(
            mint["env"]["REPOSITORY"],
            "${{ github.event.repository.name }}"
        );
        let index = steps
            .iter()
            .position(|step| step == mint)
            .unwrap_or(usize::MAX);
        let code = steps.iter().position(runs_release_plz);
        assert_eq!(
            code.is_some(),
            job.ends_with("/release-pr") || job.ends_with("/tag"),
            "{job}"
        );
        assert!(
            code.is_none_or(|code| index < code),
            "{job}: the key follows release-plz"
        );
        let last = steps.last().ok_or("no steps")?;
        assert_eq!(last["env"]["VELNOR_APP_TOKEN"], TOKEN, "{job}: {last}");
        assert_eq!(last["env"]["VELNOR_API_URL"], mint["env"]["VELNOR_API_URL"]);
        assert_eq!(
            last["if"], "${{ always() && steps.app.outputs.token != '' }}",
            "{job}: {last}"
        );
        assert_eq!(last["run"], "velnor-ci revoke-token", "{job}: {last}");
    }
    for (index, text) in workflows(RELEASE_HELPER_FLOOR)?.iter().enumerate() {
        assert!(
            !text.contains("create-github-app-token") && !text.contains("private-key"),
            "an action receives the release App key"
        );
        let minting = helpers
            .keys()
            .filter(|job| job.starts_with(&format!("{index}/")))
            .count();
        assert_eq!(
            text.matches("secrets.RELEASE_APP_PRIVATE_KEY").count(),
            minting,
            "workflow {index}: the release App key is referenced outside the mint steps"
        );
    }
    Ok(())
}

#[test]
fn a_release_below_helper_0_1_143_is_refused_because_preflight_takes_the_app()
-> TestResult {
    for helper in ["0.1.114", "0.1.142"] {
        let mut view = release_view(&[APP], Some("roots = [\".\"]\n"))?;
        view.files
            .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
        let refused = expected_files(&view).err();
        assert!(
            matches!(&refused, Some(GenerateError::PreflightAppHelperTooOld(found)) if found.to_string() == helper),
            "{helper}: {refused:?}"
        );
        if helper == "0.1.142" {
            let message = refused.map_or_default(|error| error.to_string());
            assert!(
                message.contains("pin velnor-ci 0.1.143 or later"),
                "{message}"
            );
        }
    }
    let mut view = release_view(&[APP], Some("roots = [\".\"]\n"))?;
    view.files.insert(
        LOCK_PATH,
        LOCK.replace("0.1.81", RELEASE_HELPER_FLOOR).into_bytes(),
    );
    let accepted = expected_files(&view);
    assert!(accepted.is_ok(), "{:?}", accepted.as_ref().err());
    Ok(())
}
