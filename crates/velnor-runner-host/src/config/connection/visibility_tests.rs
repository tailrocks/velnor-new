// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::workflow_run::RepositoryVisibility;

use crate::config::{ConnectionId, HostConfig, build_job_authority_policy_json};
use crate::error::HostError;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

const SOURCE_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const INVENTORY: &str = r#"{"schema_version":1,"generator_source_sha":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","inventory_sha256":"874cb3ddb3852071a5d20fa24e750e88cd21050a0206fbd9b30dd35fad143b32","workflows":[{"path":".github/workflows/ci.yml","content_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","calls":[],"jobs":[{"root_path":".github/workflows/ci.yml","workflow_path":".github/workflows/ci.yml","job_key":"build","role":"verification","contexts":[{"event":"push","branch_filters":["main"],"tag_filters":[],"pull_request_base_branches":[]}],"permissions_declared":true,"permissions":{"contents":"read"},"secrets":[],"environments":[],"condition_sha256":null,"concurrency":null,"needs":[]}]}]}"#;
const REPOSITORY_POLICY: &str = "mode = \"repository\"\nbranches = []\ntag_prefixes = []\nevents = [\"push\"]\npull_request_rules = []";
const BRANCH_POLICY: &str = "mode = \"branch_restricted\"\nbranches = [\"main\"]\ntag_prefixes = []\nevents = [\"push\"]\npull_request_rules = []";
const OFFICIAL_HOST: &str = "launch_mode = \"official-runner\"\nmax_jobs = 1\n[host.resources]\nrunner_cpu_millicores = 2000\nrunner_memory_bytes = 4294967296\ndind_cpu_millicores = 1000\ndind_memory_bytes = 2147483648\noperational_memory_reserve_bytes = 1073741824\n[docker]\ncontext = \"orbstack\"\nplatform = \"linux/amd64\"\nendpoint = \"unix:///docker.sock\"\n";
const RUST_RUNNER_HOST: &str = "launch_mode = \"rust-runner\"\nmax_jobs = 1\n[host.machine_disk]\nstore_budget_gib = 228\n[docker]\nplatform = \"linux/arm64\"\n";
const CREDENTIAL: &str = "credential_ref = \"keychain:velnor.test/conn-test-1\"\n";

fn draft(host: &str, policy: &str) -> String {
    format!(
        "schema = 2\n[[connections]]\nconnection_id = \"conn-test-1\"\nrepository_id = 42\nrepository = \"owner/repo\"\n{CREDENTIAL}[connections.scale_set]\nname = \"ubuntu-26.04-scale-set\"\nlabels = [\"velnor\", \"ubuntu-26.04-scale-set\"]\n[connections.source_policy]\n{policy}\n[host]\n{host}"
    )
}

fn covered(host: &str, policy: &str) -> TestResult<String> {
    let config = HostConfig::parse_draft(&draft(host, policy))?;
    let id = ConnectionId::parse("conn-test-1")?;
    let connection = config.connection(&id).ok_or("connection missing")?;
    let json =
        build_job_authority_policy_json(connection, INVENTORY, SOURCE_SHA, &"b".repeat(64), 1)?;
    Ok(config
        .with_job_authority_policy_json(&id, &json)?
        .to_toml()?)
}

fn made_public(text: &str) -> String {
    text.replacen(
        CREDENTIAL,
        &format!("{CREDENTIAL}repository_visibility = \"public\"\n"),
        1,
    )
}

fn only_connection(config: &HostConfig) -> TestResult<&super::RepositoryConnection> {
    config
        .connections()
        .first()
        .ok_or_else(|| "connection missing".into())
}

#[test]
fn a_public_repository_is_admitted_in_rust_runner_repository_mode_and_round_trips() -> TestResult<()>
{
    let text = made_public(&covered(RUST_RUNNER_HOST, REPOSITORY_POLICY)?);
    let config = HostConfig::parse(&text)?;
    assert_eq!(
        only_connection(&config)?.repository_visibility,
        RepositoryVisibility::Public
    );
    let saved = config.to_toml()?;
    assert!(saved.contains("repository_visibility = \"public\""));
    assert_eq!(HostConfig::parse(&saved)?, config);
    Ok(())
}

#[test]
fn a_public_repository_is_refused_in_every_other_mode() -> TestResult<()> {
    let official = made_public(&covered(OFFICIAL_HOST, REPOSITORY_POLICY)?);
    let branch = made_public(&covered(RUST_RUNNER_HOST, BRANCH_POLICY)?);
    for text in [official, branch] {
        assert_eq!(
            HostConfig::parse(&text),
            Err(HostError::PublicRepositoryNotAdmitted)
        );
    }
    Ok(())
}

#[test]
fn a_public_repository_without_a_job_authority_policy_is_refused() -> TestResult<()> {
    let text = made_public(&draft(RUST_RUNNER_HOST, REPOSITORY_POLICY));
    assert!(HostConfig::parse_draft(&text).is_ok());
    assert!(HostConfig::parse(&text).is_err());
    Ok(())
}

#[test]
fn a_private_repository_is_admitted_in_every_mode_and_saves_no_visibility_key() -> TestResult<()> {
    for (host, policy) in [
        (OFFICIAL_HOST, BRANCH_POLICY),
        (OFFICIAL_HOST, REPOSITORY_POLICY),
        (RUST_RUNNER_HOST, BRANCH_POLICY),
        (RUST_RUNNER_HOST, REPOSITORY_POLICY),
    ] {
        let text = covered(host, policy)?;
        assert!(!text.contains("repository_visibility"), "{text}");
        assert_eq!(
            only_connection(&HostConfig::parse(&text)?)?.repository_visibility,
            RepositoryVisibility::Private
        );
    }
    Ok(())
}

#[test]
fn the_identity_of_a_connection_ignores_its_visibility_and_nothing_else() -> TestResult<()> {
    let private = HostConfig::parse_draft(&draft(RUST_RUNNER_HOST, REPOSITORY_POLICY))?;
    let public =
        HostConfig::parse_draft(&made_public(&draft(RUST_RUNNER_HOST, REPOSITORY_POLICY)))?;
    let (private, public) = (only_connection(&private)?, only_connection(&public)?);
    assert_eq!(
        private.canonical_identity_bytes()?,
        public.canonical_identity_bytes()?
    );
    assert!(private.same_identity(public));
    let other = HostConfig::parse_draft(&draft(RUST_RUNNER_HOST, BRANCH_POLICY))?;
    assert!(!private.same_identity(only_connection(&other)?));
    Ok(())
}

#[test]
fn the_canonical_identity_of_a_private_connection_is_unchanged() -> TestResult<()> {
    let config = HostConfig::parse_draft(&draft(RUST_RUNNER_HOST, REPOSITORY_POLICY))?;
    assert_eq!(
        String::from_utf8(only_connection(&config)?.canonical_identity_bytes()?)?,
        GOLDEN_IDENTITY
    );
    Ok(())
}

const GOLDEN_IDENTITY: &str = r#"{"connection_id":"conn-test-1","repository_id":42,"repository":"owner/repo","credential_ref":"keychain:velnor.test/conn-test-1","scale_set":{"name":"ubuntu-26.04-scale-set","labels":["velnor","ubuntu-26.04-scale-set"]},"source_policy":{"mode":"repository","branches":[],"tag_prefixes":[],"events":["push"],"pull_request_rules":[]}}"#;
