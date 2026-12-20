// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_rust::LOCK_PATH;

use crate::base_save::pinned;
use crate::declared_fixture::{DECLARED_FILE, JOB, workflow};
use crate::facts::TestResult;
use crate::gate_runner::{GATE, GATE_SET, SCALE_SET, declared, repinned};
use crate::golden::{load, samples};
use crate::release_fixture::{APP, LOCK, release_view};

const ON: &str = "[workflow.on.workflow_dispatch]\n";
const BINARY: &str =
    "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\n";
const OTHER_POOL: &str = "velnor-box";

fn gated(
    release_toml: &str,
    workflows: Option<&str>,
) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut view = release_view(&[APP], Some(release_toml))?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", GATE).into_bytes());
    view.files.insert(
        RepoPath::new(".velnor/rust-ci.toml")?,
        format!(
            "full_run = \"off\"\nrunner = '{SCALE_SET}'\n{}",
            declared(GATE_SET)
        )
        .into_bytes(),
    );
    if let Some(text) = workflows {
        view.files.insert(
            RepoPath::new(".velnor/workflows.toml")?,
            text.as_bytes().to_vec(),
        );
    }
    Ok(view)
}

fn check(label: &str) -> String {
    format!(
        "{BINARY}\n[[checks]]\nname = \"Lint\"\nrun = \"bash scripts/lint.sh\"\nruns_on = \"{label}\"\n"
    )
}

fn declared_workflow(label: &str) -> String {
    workflow(&format!("runner = \"{label}\""), ON, JOB)
}

#[test]
fn a_workflow_of_workflows_toml_may_not_run_on_the_gate_runner() -> TestResult {
    let release = format!("{BINARY}\n");
    let control = gated(&release, Some(&declared_workflow(OTHER_POOL)))?;
    expected_files(&control).map_err(|error| format!("{DECLARED_FILE}: {error}"))?;
    let on_gate = gated(&release, Some(&declared_workflow(GATE_SET)))?;
    let error = expected_files(&on_gate).err().ok_or("accepted")?;
    assert!(matches!(error, GenerateError::Workflows(_)), "{error}");
    Ok(())
}

#[test]
fn a_release_check_may_not_run_on_the_gate_runner() -> TestResult {
    let control = gated(&check(OTHER_POOL), None)?;
    expected_files(&control).map_err(|error| error.to_string())?;
    let on_gate = gated(&check(GATE_SET), None)?;
    let error = expected_files(&on_gate).err().ok_or("accepted")?;
    let GenerateError::GateRunnerRunsReleaseCheck(label) = &error else {
        return Err(format!("unexpected error: {error}").into());
    };
    assert_eq!(label, GATE_SET);
    Ok(())
}

const EVERY_POOL: &str = "[crates_mirror]\nrunner = 'velnor-mirror'\ntrusted_runner = 'velnor-mirror-trusted'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n[[test_groups]]\nroot = '.'\nname = 'slow'\nfilter = 'test(~slow)'\nrunner = 'ubuntu-26.04-group'\n[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\npackages = ['package-0']\nfilter = 'package(package-0) and test(~local::)'\nexclusive = true\nlint = true\ndoc = true\njob = 'parallel'\nrunner = 'ubuntu-26.04-lane'\n";

const PRIVATE_POOL: &str = "[private_sources]\napp_id = 'vars.VELNOR_DEPS_APP_ID'\nprivate_key = 'secrets.VELNOR_DEPS_APP_PRIVATE_KEY'\nenvironment = 'private-sources'\nsigning_public_key = 'd75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a'\nrunner = 'ubuntu-26.04-private'\nrepositories = ['acme/shared-proto']\n";

fn listed(config: &str) -> Result<BTreeSet<&'static str>, Box<dyn std::error::Error>> {
    let facts = velnor_rust::detect(&pinned(GATE, config)?).map_err(|error| error.to_string())?;
    Ok(facts.config.runner_keys().map(|(key, _)| key).collect())
}

#[test]
fn runner_keys_lists_every_runner_label_the_parser_accepts() -> TestResult {
    let pools = format!(
        "runner = '{SCALE_SET}'\ncleanup_runner = 'ubuntu-26.04-cleanup'\ntrusted_runner = 'ubuntu-26.04-trusted'\n{}{EVERY_POOL}",
        declared(GATE_SET)
    );
    let credential = format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\ncredential_runner = 'ubuntu-26.04-credential'\n"
    );
    let mut keys = listed(&pools)?;
    keys.extend(listed(&credential)?);
    keys.extend(listed(&format!("runner = '{SCALE_SET}'\n{PRIVATE_POOL}"))?);
    for sample in ["image-plain", "image-private-handoff"] {
        let view = repinned(load(&samples().join(sample))?, None)?;
        let facts = velnor_rust::detect(&view).map_err(|error| error.to_string())?;
        keys.extend(facts.config.runner_keys().map(|(key, _)| key));
    }
    for accepted in velnor_rust::KEYS
        .iter()
        .filter(|key| key.ends_with("runner"))
    {
        assert!(
            keys.contains(accepted),
            "{accepted} is not in runner_keys(): {keys:?}"
        );
    }
    for nested in [
        "crates_mirror.runner",
        "crates_mirror.trusted_runner",
        "test_groups.runner",
        "test_lane.runner",
        "private_sources.runner",
        "image.control_runner",
        "image.publish_runner",
    ] {
        assert!(
            keys.contains(nested),
            "{nested} is not in runner_keys(): {keys:?}"
        );
    }
    Ok(())
}
