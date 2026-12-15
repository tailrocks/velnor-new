// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[path = "recovery_rows.rs"]
mod rows;

use rows::{Decision, INODE, WorkflowContent};

use crate::config::{ConnectionId, HostConfig, build_job_authority_policy_json};
use crate::error::HostError;
use crate::journal::Journal;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type RecoveryOutcome = (Vec<(String, Option<i64>)>, Result<(), HostError>);

const SOURCE_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const INVENTORY: &str = r#"{"schema_version":1,"generator_source_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","inventory_sha256":"f3d3de7aafc12c3de02915d4cc0e4dcb005d6a9b80bcb6b01541f54dcaf56ec9","workflows":[{"path":".github/workflows/ci.yml","content_sha256":"e29c555fdc068df1fb2d790a97c152c7aca6cd58a16ea1a83ce81cf323eaf617","calls":[],"jobs":[{"root_path":".github/workflows/ci.yml","workflow_path":".github/workflows/ci.yml","job_key":"build","role":"verification","contexts":[{"event":"push","branch_filters":["main"],"tag_filters":[],"pull_request_base_branches":[]}],"permissions_declared":true,"permissions":{"contents":"read"},"secrets":[],"environments":[],"condition_sha256":null,"concurrency":null,"needs":[]}]}]}"#;
const HOST: &str = "launch_mode = \"official-runner\"\nmax_jobs = 2\n[host.resources]\nrunner_cpu_millicores = 2000\nrunner_memory_bytes = 4294967296\ndind_cpu_millicores = 1000\ndind_memory_bytes = 2147483648\noperational_memory_reserve_bytes = 1073741824\n[docker]\ncontext = \"orbstack\"\nplatform = \"linux/amd64\"\nendpoint = \"unix:///docker.sock\"\n";
const POLICY: &str = "mode = \"branch_restricted\"\nbranches = [\"main\"]\ntag_prefixes = []\nevents = [\"push\"]\npull_request_rules = []";

const BEFORE_SEND: [Option<&str>; 6] = [
    None,
    Some("prepared"),
    Some("create_requested"),
    Some("container_created"),
    Some("start_requested"),
    Some("aborted"),
];

const AFTER_SEND: [&str; 9] = [
    "started",
    "wait_requested",
    "waited",
    "logs_requested",
    "output_observed",
    "stop_requested",
    "remove_requested",
    "removed",
    "quarantined",
];

fn draft() -> String {
    format!(
        "schema = 2\n[[connections]]\nconnection_id = \"conn-test-1\"\nrepository_id = 42\nrepository = \"owner/repo\"\ncredential_ref = \"keychain:velnor.test/conn-test-1\"\n[connections.scale_set]\nname = \"ubuntu-26.04-scale-set\"\nlabels = [\"velnor\", \"ubuntu-26.04-scale-set\"]\n[connections.source_policy]\n{POLICY}\n[host]\n{HOST}"
    )
}

fn policies() -> TestResult<(HostConfig, HostConfig, ConnectionId)> {
    let id = ConnectionId::parse("conn-test-1")?;
    let base = HostConfig::parse_draft(&draft())?;
    let artifact = "b".repeat(64);
    let first_json = {
        let connection = base.connection(&id).ok_or("connection missing")?;
        build_job_authority_policy_json(connection, INVENTORY, SOURCE_SHA, &artifact, 1)?
    };
    let first = base.with_job_authority_policy_json(&id, &first_json)?;
    let second_json = {
        let connection = first.connection(&id).ok_or("connection missing")?;
        build_job_authority_policy_json(connection, INVENTORY, SOURCE_SHA, &artifact, 2)?
    };
    let second = first.with_job_authority_policy_json(&id, &second_json)?;
    Ok((first, second, id))
}

fn run(rows: &[Decision]) -> TestResult<RecoveryOutcome> {
    let state = tempfile::tempdir()?;
    let (first, second, id) = policies()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let seen = runtime.block_on(observe(&state, &first, rows))?;
    drop(runtime);
    let rotation = first.ensure_job_authority_rotation_settled(&second, state.path(), &id);
    Ok((seen, rotation))
}

async fn observe(
    state: &tempfile::TempDir,
    config: &HostConfig,
    decisions: &[Decision],
) -> TestResult<Vec<(String, Option<i64>)>> {
    let path = state.path().join("launch.db");
    let journal = Journal::open(&path).await?;
    let intent_ids = rows::seed(&journal, config, decisions).await?;
    drop(journal);

    let journal = Journal::open(&path).await?;
    journal.recover_after_restart_without_authority().await?;
    let connection = journal.connection().await?;
    let mut seen = Vec::with_capacity(decisions.len());
    for intent_id in intent_ids {
        seen.push(delivery(&connection, intent_id).await?);
    }
    drop(connection);
    drop(journal);
    Ok(seen)
}

async fn delivery(
    connection: &turso::Connection,
    intent_id: i64,
) -> TestResult<(String, Option<i64>)> {
    let mut rows = connection
        .query(
            "SELECT delivery_state, decision_file_inode FROM connection_execution_decisions WHERE intent_id = ?1",
            [intent_id],
        )
        .await?;
    let row = rows.next().await?.ok_or("missing decision")?;
    Ok((row.get::<String>(0)?, row.get::<Option<i64>>(1)?))
}

#[test]
fn recovery_abandons_a_prepared_execution_decision() -> TestResult {
    let (seen, rotation) = run(&[Decision::prepared()])?;
    assert_eq!(seen, vec![("abandoned".to_owned(), None)]);
    assert_eq!(rotation, Ok(()));
    Ok(())
}

#[test]
fn recovery_leaves_a_delivered_execution_decision_delivered() -> TestResult {
    let (seen, rotation) = run(&[Decision::delivered()])?;
    assert_eq!(seen, vec![("delivered".to_owned(), Some(INODE))]);
    assert_eq!(rotation, Ok(()));
    Ok(())
}

#[test]
fn recovery_rejects_unapproved_workflow_content_before_preparing_decision() -> TestResult {
    let state = tempfile::tempdir()?;
    let (config, _, _) = policies()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(async {
        let journal = Journal::open(&state.path().join("launch.db")).await?;
        rows::prepare_with_workflow(&journal, &config, WorkflowContent::Modified).await
    });
    assert!(result.is_err());
    Ok(())
}

#[test]
fn recovery_abandons_an_uncertain_execution_decision_before_launch_send() -> TestResult {
    for phase in BEFORE_SEND {
        let mut seeded = vec![Decision::uncertain(phase)];
        if phase.is_none() {
            seeded.push(Decision::requested());
        }
        let (seen, rotation) = run(&seeded).map_err(|error| format!("{phase:?}: {error:?}"))?;
        assert_eq!(seen[0], ("abandoned".to_owned(), None));
        if phase.is_none() {
            assert_eq!(seen[1], ("uncertain".to_owned(), None));
            assert_eq!(rotation, Err(HostError::JobAuthorityRotationHeld));
        } else {
            assert_eq!(rotation, Ok(()));
        }
    }
    Ok(())
}

#[test]
fn recovery_keeps_an_uncertain_execution_decision_after_launch_send() -> TestResult {
    for phase in AFTER_SEND {
        let (seen, rotation) = run(&[Decision::uncertain(Some(phase))])
            .map_err(|error| format!("{phase}: {error:?}"))?;
        assert_eq!(seen, vec![("uncertain".to_owned(), None)]);
        assert_eq!(rotation, Err(HostError::JobAuthorityRotationHeld));
    }
    Ok(())
}
