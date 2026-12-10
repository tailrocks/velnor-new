// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use velnor_model::RepoPath;

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::gate_runner::{declared, repinned};
use crate::golden::{load, samples};

const GATE: &str = "0.1.129";
const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const GATE_SET: &str = "ubuntu-26.04-gate";
const POOL: &str = "ubuntu-26.04-pool";
const SIGNING_KEY: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

fn refused(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    let error = expected_files(&pinned(GATE, config)?)
        .err()
        .ok_or_else(|| format!("accepted: {config:?}"))?;
    Ok(error.to_string())
}

fn accepted(config: &str) -> TestResult {
    expected_files(&pinned(GATE, config)?).map_err(|error| format!("{config:?}: {error}"))?;
    Ok(())
}

#[test]
fn a_plain_gate_runner_is_refused_naming_the_table_form() -> TestResult {
    let message = refused(&format!("runner = '{SCALE_SET}'\ngate_runner = '{GATE_SET}'\n"))?;
    for expected in ["labels = [", "ephemeral = true"] {
        assert!(message.contains(expected), "{message}");
    }
    Ok(())
}

#[test]
fn a_gate_runner_without_ephemeral_true_is_refused() -> TestResult {
    let missing = format!("runner = '{SCALE_SET}'\ngate_runner = {{ labels = ['{GATE_SET}'] }}\n");
    let declared_false = format!(
        "runner = '{SCALE_SET}'\ngate_runner = {{ labels = ['{GATE_SET}'], ephemeral = false }}\n"
    );
    for config in [missing, declared_false] {
        let message = refused(&config)?;
        assert!(message.contains("not declared ephemeral"), "{message}");
    }
    Ok(())
}

#[test]
fn an_undeclared_gate_runner_is_refused_whatever_trusted_and_self_hosted_only_say() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\ntrusted_runner = '{POOL}'\ngate_runner = {{ labels = ['{GATE_SET}'] }}\n"
    );
    let message = refused(&config)?;
    assert!(message.contains("not declared ephemeral"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_runner_is_refused() -> TestResult {
    let message = refused(&format!("runner = '{SCALE_SET}'\n{}", declared(SCALE_SET)))?;
    assert!(message.contains("same pool as runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_a_test_group_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[[test_groups]]\nroot = '.'\nname = 'slow'\nfilter = 'test(~slow)'\nrunner = '{GATE_SET}'\n",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as test_groups.runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_that_a_hosted_test_group_declares_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[[test_groups]]\nroot = '.'\nname = 'slow'\nfilter = 'test(~slow)'\nrunner = '{GATE_SET}'\nhosted = true\n",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as test_groups.runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_crates_mirror_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[crates_mirror]\nrunner = '{GATE_SET}'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as crates_mirror.runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_credential_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\ncredential_runner = '{GATE_SET}'\n{}",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as credential_runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_cleanup_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\ncleanup_runner = '{GATE_SET}'\n{}",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as cleanup_runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_on_a_label_of_unknown_platform_is_refused() -> TestResult {
    let config = format!("runner = 'velnor-box'\n{}", declared("velnor-gate"));
    let message = refused(&config)?;
    assert!(message.contains("gate_runner"), "{message}");
    Ok(())
}

#[test]
fn an_ephemeral_linux_x64_gate_runner_is_accepted() -> TestResult {
    accepted(&format!("runner = '{SCALE_SET}'\n{}", declared(GATE_SET)))
}

#[test]
fn a_gate_runner_equal_to_the_private_sources_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[private_sources]\napp_id = 'vars.VELNOR_DEPS_APP_ID'\nprivate_key = 'secrets.VELNOR_DEPS_APP_PRIVATE_KEY'\nenvironment = 'private-sources'\nsigning_public_key = '{SIGNING_KEY}'\nrunner = '{GATE_SET}'\nrepositories = ['acme/shared-proto']\n",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as private_sources.runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_test_lane_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\npackages = ['single-crate']\nfilter = 'package(single-crate) and test(~local::)'\nexclusive = true\nlint = true\ndoc = true\njob = 'parallel'\nrunner = '{GATE_SET}'\n",
        declared(GATE_SET)
    );
    let message = refused(&config)?;
    assert!(message.contains("same pool as test_lane.runner"), "{message}");
    Ok(())
}

fn sample_refusal(name: &str, from: &str, to: &str, label: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut view = repinned(load(&samples().join(name))?, Some(declared(label)))?;
    let path = RepoPath::new(".velnor/rust-ci.toml")?;
    let text = String::from_utf8(view.files.get(&path).ok_or("no rust-ci.toml")?.clone())?;
    view.files.insert(path, text.replace(from, to).into_bytes());
    let error = expected_files(&view).err().ok_or_else(|| format!("{name} accepted"))?;
    Ok(error.to_string())
}

#[test]
fn a_gate_runner_equal_to_the_image_control_runner_is_refused() -> TestResult {
    let label = "ubuntu-26.04-control";
    let message = sample_refusal(
        "image-private-handoff",
        "control_runner = \"ubuntu-slim\"",
        &format!("control_runner = \"{label}\""),
        label,
    )?;
    assert!(message.contains("same pool as image.control_runner"), "{message}");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_image_publish_runner_is_refused() -> TestResult {
    let label = "ubuntu-26.04-scale-set-publish";
    let line = format!("publish_runner = \"{label}\"");
    let message = sample_refusal("image-plain", &line, &line, label)?;
    assert!(message.contains("same pool as image.publish_runner"), "{message}");
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_is_refused_without_a_hosted_key() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared("ubuntu-26.04"));
    let message = refused(&config)?;
    assert!(message.contains("looks GitHub-hosted"), "{message}");
    Ok(())
}
