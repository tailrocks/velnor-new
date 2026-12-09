// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    ApprovedJobAuthorityPolicy, ApprovedWorkflow, ContentDigests, WorkflowCall,
    build_job_authority_policy_json, sha256,
};
use crate::config::{ConnectionId, HostConfig};
use crate::error::HostError;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const SOURCE_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const INVENTORY: &str = r#"{"schema_version":1,"generator_source_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","inventory_sha256":"874cb3ddb3852071a5d20fa24e750e88cd21050a0206fbd9b30dd35fad143b32","workflows":[{"path":".github/workflows/ci.yml","content_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","calls":[],"jobs":[{"root_path":".github/workflows/ci.yml","workflow_path":".github/workflows/ci.yml","job_key":"build","role":"verification","contexts":[{"event":"push","branch_filters":["main"],"tag_filters":[],"pull_request_base_branches":[]}],"permissions_declared":true,"permissions":{"contents":"read"},"secrets":[],"environments":[],"condition_sha256":null,"concurrency":null,"needs":[]}]}]}"#;
const BRANCH_POLICY: &str = "mode = \"branch_restricted\"\nbranches = [\"main\"]\ntag_prefixes = []\nevents = [\"push\"]\npull_request_rules = []";
const OFFICIAL_HOST: &str = "launch_mode = \"official-runner\"\nmax_jobs = 1\n[host.resources]\nrunner_cpu_millicores = 2000\nrunner_memory_bytes = 4294967296\ndind_cpu_millicores = 1000\ndind_memory_bytes = 2147483648\noperational_memory_reserve_bytes = 1073741824\n[docker]\ncontext = \"orbstack\"\nplatform = \"linux/amd64\"\nendpoint = \"unix:///docker.sock\"\n";
const CREDENTIAL: &str = "credential_ref = \"keychain:velnor.test/conn-test-1\"\n";

fn draft(host: &str, policy: &str) -> String {
    format!(
        "schema = 2\n[[connections]]\nconnection_id = \"conn-test-1\"\nrepository_id = 42\nrepository = \"owner/repo\"\n{CREDENTIAL}[connections.scale_set]\nname = \"ubuntu-26.04-scale-set\"\nlabels = [\"velnor\", \"ubuntu-26.04-scale-set\"]\n[connections.source_policy]\n{policy}\n[host]\n{host}"
    )
}

const REUSABLE: &str = ".github/workflows/reusable.yml";

fn digest(fill: &str) -> String {
    fill.repeat(64)
}

fn both(low: &str, high: &str) -> Result<ContentDigests, serde_json::Error> {
    serde_json::from_value(serde_json::json!([digest(low), digest(high)]))
}

fn one(fill: &str) -> ContentDigests {
    ContentDigests::one(digest(fill))
}

fn id() -> TestResult<ConnectionId> {
    Ok(ConnectionId::parse("conn-test-1")?)
}

fn base() -> TestResult<HostConfig> {
    Ok(HostConfig::parse_draft(&draft(
        OFFICIAL_HOST,
        BRANCH_POLICY,
    ))?)
}

fn policy(config: &HostConfig, generation: u64) -> TestResult<ApprovedJobAuthorityPolicy> {
    let connection = config.connection(&id()?).ok_or("connection missing")?;
    let json = build_job_authority_policy_json(
        connection,
        INVENTORY,
        SOURCE_SHA,
        &"b".repeat(64),
        generation,
    )?;
    Ok(serde_json::from_str(&json)?)
}

fn sealed(mut policy: ApprovedJobAuthorityPolicy) -> TestResult<String> {
    policy.policy_sha256 = sha256(&policy.canonical_json()?);
    Ok(serde_json::to_string(&policy)?)
}

fn with_call(
    mut policy: ApprovedJobAuthorityPolicy,
    root: ContentDigests,
    called: ContentDigests,
    recorded: ContentDigests,
) -> ApprovedJobAuthorityPolicy {
    policy.workflows[0].content_sha256 = root;
    policy.workflows[0].calls.push(WorkflowCall {
        repository_id: 42,
        path: REUSABLE.to_owned(),
        content_sha256: recorded,
    });
    policy.workflows.push(ApprovedWorkflow {
        repository_id: 42,
        path: REUSABLE.to_owned(),
        content_sha256: called,
        calls: Vec::new(),
        jobs: Vec::new(),
    });
    policy
}

fn connect(config: &HostConfig, policy_json: &str) -> Result<HostConfig, HostError> {
    config.with_job_authority_policy_json(&id().map_err(|_| HostError::Config)?, policy_json)
}

fn connected(config: &HostConfig, policy: ApprovedJobAuthorityPolicy) -> TestResult<HostConfig> {
    Ok(connect(config, &sealed(policy)?)?)
}

fn stored(config: &HostConfig) -> TestResult<&ApprovedJobAuthorityPolicy> {
    config
        .job_authority_policies
        .iter()
        .find(|policy| policy.connection_id().as_str() == "conn-test-1")
        .ok_or_else(|| "policy missing".into())
}

fn rotation(connected: u64, requested: u64) -> Result<HostConfig, HostError> {
    Err(HostError::JobAuthorityRotation {
        connected,
        requested,
    })
}

#[test]
fn connect_accepts_generation_plus_one_with_equal_binding() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let second = connected(&first, policy(&first, 2)?)?;
    assert_eq!(stored(&second)?.generation(), 2);
    assert_eq!(second.job_authority_policies.len(), 1);
    assert_eq!(HostConfig::parse(&second.to_toml()?)?, second);
    Ok(())
}

#[test]
fn connect_twice_with_the_same_generation_plus_one_is_idempotent() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let json = sealed(policy(&first, 2)?)?;
    let once = connect(&first, &json)?;
    let twice = connect(&once, &json)?;
    assert_eq!(once.to_toml()?, twice.to_toml()?);
    assert_eq!(stored(&twice)?.generation(), 2);
    Ok(())
}

#[test]
fn connect_refuses_generation_plus_two() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    assert_eq!(
        connect(&first, &sealed(policy(&first, 3)?)?),
        rotation(1, 3)
    );
    assert_eq!(stored(&first)?.generation(), 1);
    Ok(())
}

#[test]
fn connect_refuses_a_lower_generation() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let second = connected(&first, policy(&first, 2)?)?;
    assert_eq!(
        connect(&second, &sealed(policy(&second, 1)?)?),
        rotation(2, 1)
    );
    assert_eq!(stored(&second)?.generation(), 2);
    Ok(())
}

#[test]
fn connect_refuses_the_same_generation_with_different_content() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let mut changed = policy(&first, 1)?;
    changed.workflows[0].content_sha256 = one("c");
    assert_eq!(connect(&first, &sealed(changed)?), rotation(1, 1));
    Ok(())
}

#[test]
fn connect_refuses_a_changed_binding() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let mut changed = policy(&first, 2)?;
    changed.binding_sha256 = digest("d");
    assert_eq!(connect(&first, &sealed(changed)?), rotation(1, 2));
    Ok(())
}

#[test]
fn connect_refuses_a_policy_of_another_connection() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let json = sealed(policy(&first, 2)?)?.replace("conn-test-1", "conn-test-2");
    assert_eq!(connect(&first, &json), Err(HostError::Config));
    Ok(())
}

#[test]
fn connect_refuses_generation_plus_one_with_a_foreign_repository_id() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let mut foreign = policy(&first, 2)?;
    foreign.workflows[0].repository_id = 43;
    assert_eq!(connect(&first, &sealed(foreign)?), Err(HostError::Config));
    assert_eq!(stored(&first)?.generation(), 1);
    Ok(())
}

#[test]
fn two_content_sha256_values_admit_exactly_those_and_only_for_their_path() -> TestResult {
    let config = base()?;
    let policy = with_call(policy(&config, 1)?, both("1", "2")?, one("3"), one("3"));
    let config = connected(&config, policy)?;
    assert_eq!(HostConfig::parse(&config.to_toml()?)?, config);
    let policy = stored(&config)?;
    let root = policy
        .workflow_content_sha256(42, ".github/workflows/ci.yml")
        .ok_or("root missing")?;
    let reusable = policy
        .workflow_content_sha256(42, REUSABLE)
        .ok_or("reusable missing")?;
    assert!(root.admits(&digest("1")) && root.admits(&digest("2")));
    assert!(!root.admits(&digest("3")) && !root.admits(&digest("4")));
    assert!(reusable.admits(&digest("3")) && !reusable.admits(&digest("2")));
    Ok(())
}

#[test]
fn a_call_digest_set_must_equal_its_target_digest_set_in_both_directions() -> TestResult {
    let config = base()?;
    for (called, recorded) in [(both("1", "2")?, one("1")), (one("1"), both("1", "2")?)] {
        let policy = with_call(policy(&config, 1)?, one("5"), called, recorded);
        assert_eq!(connect(&config, &sealed(policy)?), Err(HostError::Config));
    }
    let policy = with_call(
        policy(&config, 1)?,
        one("5"),
        both("1", "2")?,
        both("1", "2")?,
    );
    assert!(connected(&config, policy).is_ok());
    Ok(())
}

#[test]
fn rotation_to_one_digest_refuses_the_dropped_digest() -> TestResult {
    let first = {
        let mut wide = policy(&base()?, 1)?;
        wide.workflows[0].content_sha256 = both("1", "2")?;
        connected(&base()?, wide)?
    };
    let mut narrow = policy(&first, 2)?;
    narrow.workflows[0].content_sha256 = one("2");
    let second = connected(&first, narrow)?;
    let digests = stored(&second)?
        .workflow_content_sha256(42, ".github/workflows/ci.yml")
        .ok_or("root missing")?;
    assert!(digests.admits(&digest("2")) && !digests.admits(&digest("1")));
    Ok(())
}

#[test]
fn an_equal_or_unsorted_digest_pair_is_refused() -> TestResult {
    let config = base()?;
    for pair in [both("1", "1")?, both("2", "1")?] {
        let mut candidate = policy(&config, 1)?;
        candidate.workflows[0].content_sha256 = pair;
        assert_eq!(
            connect(&config, &sealed(candidate)?),
            Err(HostError::Config)
        );
    }
    Ok(())
}

#[test]
fn third_content_sha256_per_path_is_refused() -> TestResult {
    let config = base()?;
    let pair = format!(r#""content_sha256":["{}","{}"]"#, digest("1"), digest("2"));
    let triple = format!(
        r#""content_sha256":["{}","{}","{}"]"#,
        digest("1"),
        digest("2"),
        digest("3")
    );
    let candidate = with_call(
        policy(&config, 1)?,
        both("1", "2")?,
        both("1", "2")?,
        both("1", "2")?,
    );
    let content = String::from_utf8(candidate.canonical_json()?)?;
    let widened = sha256(content.replace(&pair, &triple).as_bytes());
    let json = sealed(candidate)?
        .replace(&sha256(content.as_bytes()), &widened)
        .replace(&pair, &triple);
    assert!(json.contains(&triple));
    assert!(serde_json::from_str::<ApprovedJobAuthorityPolicy>(&json).is_err());
    assert_eq!(connect(&config, &json), Err(HostError::Config));
    Ok(())
}

#[test]
fn connect_refuses_two_digests_over_changed_jobs_and_accepts_them_over_the_same_jobs() -> TestResult
{
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let mut widened = policy(&first, 2)?;
    widened.workflows[0].content_sha256 = both("a", "b")?;
    widened.workflows[0].jobs[0]
        .permissions
        .insert("issues".to_owned(), super::PermissionLevel::Read);
    assert_eq!(
        connect(&first, &sealed(widened)?).err(),
        Some(HostError::JobAuthorityChangeover)
    );

    let mut same = policy(&first, 2)?;
    same.workflows[0].content_sha256 = both("a", "b")?;
    let second = connected(&first, same)?;
    let digests = stored(&second)?
        .workflow_content_sha256(42, ".github/workflows/ci.yml")
        .ok_or("root missing")?;
    assert!(digests.admits(&digest("a")) && digests.admits(&digest("b")));
    Ok(())
}

fn journal_with(rows: &[(&str, &str)]) -> TestResult<tempfile::TempDir> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("launch.db");
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let database = turso::Builder::new_local(path.to_str().ok_or("path")?)
            .build()
            .await?;
        let connection = database.connect()?;
        connection
            .execute(
                "CREATE TABLE connection_execution_decisions (connection_id TEXT NOT NULL, delivery_state TEXT NOT NULL)",
                (),
            )
            .await?;
        for (connection_id, delivery_state) in rows {
            connection
                .execute(
                    "INSERT INTO connection_execution_decisions (connection_id, delivery_state) VALUES (?1, ?2)",
                    (*connection_id, *delivery_state),
                )
                .await?;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    Ok(directory)
}

#[test]
fn a_rotation_is_held_while_a_launch_decision_of_the_connection_is_unsettled() -> TestResult {
    let first = connected(&base()?, policy(&base()?, 1)?)?;
    let second = connected(&first, policy(&first, 2)?)?;
    let id = id()?;
    let settle =
        |state: &std::path::Path| first.ensure_job_authority_rotation_settled(&second, state, &id);

    let no_journal = tempfile::tempdir()?;
    assert_eq!(settle(no_journal.path()), Ok(()));
    let uncertain = journal_with(&[("conn-test-1", "uncertain")])?;
    assert_eq!(
        settle(uncertain.path()),
        Err(HostError::JobAuthorityRotationHeld)
    );
    assert_eq!(
        first.ensure_job_authority_rotation_settled(&first, uncertain.path(), &id),
        Ok(())
    );
    let delivered = journal_with(&[("conn-test-1", "delivered")])?;
    assert_eq!(settle(delivered.path()), Ok(()));
    let foreign = journal_with(&[("conn-test-2", "uncertain")])?;
    assert_eq!(settle(foreign.path()), Ok(()));
    Ok(())
}
