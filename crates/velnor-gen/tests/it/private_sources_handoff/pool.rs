// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use velnor_gen::{GenerateError, PrivateSourcesRefusal, expected_files};
use velnor_model::{RepoPath, RepoView, WORKFLOW_PATH};
use velnor_rust::LOCK_PATH;

use super::{HANDOFF_SECTION, PRODUCER, ci_view, release_repo};
use crate::facts::TestResult;
use crate::yaml_tree::document;

const BEFORE_QUEUE: &str = "0.1.142";
const QUEUE: &str = "0.1.143";
const POOL: &str = "ubuntu-26.04-scale-set";
const LANE_POOL: &str = "ubuntu-26.04-scale-set-lane";
const PRODUCER_POOL: &str = "ubuntu-26.04-scale-set-small";
const KEY_WAIT: u64 = 15;
const QUEUE_WAIT: u64 = 120;
const FETCH_AND_UPLOAD: u64 = 10;

type Files = BTreeMap<RepoPath, String>;

fn config(head: &str, producer: &str) -> String {
    let section = HANDOFF_SECTION.replace(
        "[private_sources]\n",
        &format!("[private_sources]\nrunner = '{producer}'\n"),
    );
    format!("runner = '{POOL}'\nhosted = false\n{head}{section}")
}

fn lane() -> String {
    format!(
        "\n[[test_lane]]\nroot = \".\"\nall_features = true\njob = \"parallel\"\nrunner = \"{LANE_POOL}\"\nhosted = false\n"
    )
}

fn ci(config: &str) -> Result<RepoView, Box<dyn Error>> {
    ci_view(&["Cargo.toml"], config)
}

fn pinned(mut view: RepoView, helper: &str) -> Result<RepoView, Box<dyn Error>> {
    let lock = String::from_utf8(view.files.remove(&LOCK_PATH).ok_or("no lock")?)?;
    let older = lock
        .strip_prefix("version = \"")
        .and_then(|rest| rest.split('"').next())
        .ok_or("no pinned version")?;
    view.files
        .insert(LOCK_PATH, lock.replace(older, helper).into_bytes());
    Ok(view)
}

fn generated(view: RepoView, helper: &str) -> Result<Result<Files, GenerateError>, Box<dyn Error>> {
    Ok(expected_files(&pinned(view, helper)?))
}

fn assert_refused(view: RepoView, label: &str) -> TestResult {
    match generated(view, QUEUE)? {
        Err(GenerateError::PrivateSources(PrivateSourcesRefusal::ProducerSharesPool {
            label: named,
            job,
            ..
        })) => {
            assert!(named.eq_ignore_ascii_case(label), "{named}");
            assert_ne!(job, PRODUCER);
            Ok(())
        }
        Err(other) => Err(other.into()),
        Ok(_) => Err(format!("accepted a producer that shares {label}").into()),
    }
}

#[test]
fn a_producer_on_the_self_hosted_pool_of_a_waiting_job_is_refused() -> TestResult {
    assert_refused(ci(&config("", POOL))?, POOL)?;
    assert_refused(ci(&config("", &POOL.replace("scale", "Scale")))?, POOL)?;
    assert_refused(ci(&format!("{}{}", config("", LANE_POOL), lane()))?, LANE_POOL)?;
    let mixed_case = LANE_POOL.replace("lane", "Lane");
    assert_refused(ci(&format!("{}{}", config("", &mixed_case), lane()))?, LANE_POOL)?;
    assert_refused(release_repo(&config("", POOL))?, POOL)
}

#[test]
fn the_declaration_and_not_the_spelling_of_a_label_decides() -> TestResult {
    for named in ["ubuntu-26.04", "ubuntu-26.04-8core", "ubuntu-26.04-big"] {
        let shared = config("", named).replace(&format!("runner = '{POOL}'"), &format!("runner = '{named}'"));
        assert_refused(ci(&shared)?, named)?;
        let hosted = shared.replace("hosted = false", "hosted = true");
        generated(ci(&hosted)?, QUEUE)??;
    }
    let undeclared = config("", "ubuntu-26.04-8core").replace(
        &format!("runner = '{POOL}'\nhosted = false\n"),
        "runner = 'ubuntu-26.04-8core'\n",
    );
    assert_refused(ci(&undeclared)?, "ubuntu-26.04-8core")?;
    Ok(())
}

#[test]
fn a_producer_with_a_pool_of_its_own_or_on_a_hosted_label_is_accepted() -> TestResult {
    for view in [
        ci(&config("", PRODUCER_POOL))?,
        ci(&format!("{}{}", config("", PRODUCER_POOL), lane()))?,
        release_repo(&config("", PRODUCER_POOL))?,
        ci(HANDOFF_SECTION)?,
    ] {
        generated(view, QUEUE)??;
    }
    Ok(())
}

#[test]
fn below_the_helper_that_waits_for_a_queued_producer_a_shared_pool_is_still_accepted() -> TestResult {
    generated(ci(&config("", POOL))?, BEFORE_QUEUE)??;
    Ok(())
}

#[test]
fn the_producer_may_run_as_long_as_a_short_job_may_wait_for_a_runner() -> TestResult {
    let timeout = |helper: &str| -> Result<u64, Box<dyn Error>> {
        let view = ci(&format!("timeout_minutes = 30\n{HANDOFF_SECTION}"))?;
        let mut files = generated(view, helper)??;
        document(&files.remove(&WORKFLOW_PATH).ok_or("no ci.yml")?)?["jobs"][PRODUCER]["timeout-minutes"]
            .as_u64()
            .ok_or_else(|| "no timeout".into())
    };
    let before = timeout(BEFORE_QUEUE)?;
    assert!(before - KEY_WAIT < QUEUE_WAIT, "{before}");
    assert_eq!(timeout(QUEUE)?, QUEUE_WAIT + KEY_WAIT + FETCH_AND_UPLOAD);
    Ok(())
}
