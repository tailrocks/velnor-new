// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use velnor_model::RepoPath;
use velnor_rust::{HostingError, Reason};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::gate_runner::{declared, reason_of, refusal, repinned, shared_key};
use crate::golden::{load, samples};

const GATE: &str = "0.1.130";
const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const GATE_SET: &str = "ubuntu-26.04-gate";
const POOL: &str = "ubuntu-26.04-pool";
const SIGNING_KEY: &str = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

fn shares(config: &str) -> Result<&'static str, Box<dyn std::error::Error>> {
    shared_key(refusal(config)?)
}

fn undeclared(config: &str) -> TestResult {
    let reason = refusal(config)?;
    assert!(
        matches!(reason, Reason::Hosting(HostingError::GateUndeclared(_))),
        "{reason}"
    );
    Ok(())
}

fn accepted(config: &str) -> TestResult {
    expected_files(&pinned(GATE, config)?).map_err(|error| format!("{config:?}: {error}"))?;
    Ok(())
}

#[test]
fn a_plain_gate_runner_is_refused_naming_the_table_form() -> TestResult {
    undeclared(&format!("runner = '{SCALE_SET}'\ngate_runner = '{GATE_SET}'\n"))
}

#[test]
fn a_gate_runner_without_ephemeral_true_is_refused() -> TestResult {
    let missing = format!("runner = '{SCALE_SET}'\ngate_runner = {{ labels = ['{GATE_SET}'] }}\n");
    let declared_false = format!(
        "runner = '{SCALE_SET}'\ngate_runner = {{ labels = ['{GATE_SET}'], ephemeral = false }}\n"
    );
    for config in [missing, declared_false] {
        undeclared(&config)?;
    }
    Ok(())
}

#[test]
fn an_undeclared_gate_runner_is_refused_whatever_trusted_and_self_hosted_only_say() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\ntrusted_runner = '{POOL}'\ngate_runner = {{ labels = ['{GATE_SET}'] }}\n"
    );
    undeclared(&config)
}

#[test]
fn a_gate_runner_equal_to_runner_is_refused() -> TestResult {
    assert_eq!(shares(&format!("runner = '{SCALE_SET}'\n{}", declared(SCALE_SET)))?, "runner");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_a_test_group_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[[test_groups]]\nroot = '.'\nname = 'slow'\nfilter = 'test(~slow)'\nrunner = '{GATE_SET}'\n",
        declared(GATE_SET)
    );
    assert_eq!(shares(&config)?, "test_groups.runner");
    Ok(())
}

#[test]
fn a_gate_runner_that_a_hosted_test_group_declares_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[[test_groups]]\nroot = '.'\nname = 'slow'\nfilter = 'test(~slow)'\nrunner = '{GATE_SET}'\nhosted = true\n",
        declared(GATE_SET)
    );
    assert_eq!(shares(&config)?, "test_groups.runner");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_crates_mirror_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[crates_mirror]\nrunner = '{GATE_SET}'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n",
        declared(GATE_SET)
    );
    assert_eq!(shares(&config)?, "crates_mirror.runner");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_credential_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\ncredential_runner = '{GATE_SET}'\n{}",
        declared(GATE_SET)
    );
    assert_eq!(shares(&config)?, "credential_runner");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_cleanup_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\ncleanup_runner = '{GATE_SET}'\n{}",
        declared(GATE_SET)
    );
    assert_eq!(shares(&config)?, "cleanup_runner");
    Ok(())
}

#[test]
fn a_gate_runner_on_a_label_of_unknown_platform_is_refused() -> TestResult {
    let config = format!("runner = 'velnor-box'\n{}", declared("velnor-gate"));
    let reason = refusal(&config)?;
    assert!(
        matches!(reason, Reason::InvalidValue { key: "gate_runner", .. }),
        "{reason}"
    );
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
    assert_eq!(shares(&config)?, "private_sources.runner");
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_test_lane_runner_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\npackages = ['package-0']\nfilter = 'package(package-0) and test(~local::)'\nexclusive = true\nlint = true\ndoc = true\njob = 'parallel'\nrunner = '{GATE_SET}'\n",
        declared(GATE_SET)
    );
    assert_eq!(shares(&config)?, "test_lane.runner");
    Ok(())
}

fn sample_shares(
    name: &str,
    from: &str,
    to: &str,
    label: &str,
) -> Result<&'static str, Box<dyn std::error::Error>> {
    let mut view = repinned(load(&samples().join(name))?, Some(declared(label)))?;
    let path = RepoPath::new(".velnor/rust-ci.toml")?;
    let text = String::from_utf8(view.files.get(&path).ok_or("no rust-ci.toml")?.clone())?;
    assert!(text.contains(from), "{name} lacks {from}");
    view.files.insert(path, text.replace(from, to).into_bytes());
    let error = expected_files(&view).err().ok_or_else(|| format!("{name} accepted"))?;
    shared_key(reason_of(error)?)
}

#[test]
fn a_gate_and_control_pool_that_a_third_runner_names_is_refused() -> TestResult {
    let control = "control_runner = \"ubuntu-slim\"";
    let publish = "publish_runner = \"ubuntu-26.04-scale-set-publish\"";
    let both = format!("{control}\n{publish}");
    let sources = "repositories = [\"acme/shared-proto\"]\n\n[[image]]\nname = \"cluster-svc\"\n";
    let image = "\n[[image]]\nname = \"cluster-svc\"\n";
    let to_control = "bins = [\"cluster-svc\"]\ninputs = [\"migrations\"]\npr_only_checks = [\"DCO\"]\ntimeout_minutes = 60\n";
    let handoff = format!("{sources}{to_control}{control}");
    for (from, to, label, key) in [
        (
            control,
            format!("control_runner = \"{SCALE_SET}\""),
            SCALE_SET,
            "runner",
        ),
        (
            both.as_str(),
            format!("control_runner = \"{GATE_SET}\"\npublish_runner = \"{GATE_SET}\""),
            GATE_SET,
            "image.publish_runner",
        ),
        (
            handoff.as_str(),
            format!(
                "repositories = [\"acme/shared-proto\"]\nrunner = \"{GATE_SET}\"\n{image}{to_control}control_runner = \"{GATE_SET}\""
            ),
            GATE_SET,
            "private_sources.runner",
        ),
    ] {
        assert_eq!(sample_shares("image-private-handoff", from, &to, label)?, key);
    }
    Ok(())
}

#[test]
fn a_gate_runner_equal_to_the_image_publish_runner_is_refused() -> TestResult {
    let label = "ubuntu-26.04-scale-set-publish";
    let line = format!("publish_runner = \"{label}\"");
    let key = sample_shares("image-plain", &line, &line, label)?;
    assert_eq!(key, "image.publish_runner");
    Ok(())
}

#[test]
fn a_github_hosted_gate_runner_is_refused_without_a_hosted_key() -> TestResult {
    let config = format!("runner = '{SCALE_SET}'\n{}", declared("ubuntu-26.04"));
    let reason = refusal(&config)?;
    assert!(
        matches!(reason, Reason::Hosting(HostingError::GateHosted(_))),
        "{reason}"
    );
    Ok(())
}

#[test]
fn a_mirror_trusted_runner_equal_to_the_mirror_runner_is_refused_under_its_own_key() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n[crates_mirror]\nrunner = 'velnor-mirror'\ntrusted_runner = 'velnor-mirror'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n"
    );
    let reason = refusal(&config)?;
    assert!(
        matches!(
            reason,
            Reason::InvalidValue {
                key: "crates_mirror.trusted_runner",
                ..
            }
        ),
        "{reason}"
    );
    Ok(())
}

#[test]
fn a_trusted_runner_may_equal_the_credential_runner() -> TestResult {
    accepted(&format!(
        "runner = '{SCALE_SET}'\nself_hosted_only = true\ncredential_runner = '{POOL}'\ntrusted_runner = '{POOL}'\n"
    ))
}

#[test]
fn a_gate_runner_with_job_authority_routing_is_refused() -> TestResult {
    let config = format!(
        "runner = '{SCALE_SET}'\n{}[ci]\nroute_by_job_authority = true\n",
        declared(GATE_SET)
    );
    let reason = refusal(&config)?;
    assert!(
        matches!(reason, Reason::Hosting(HostingError::GateRouted)),
        "{reason}"
    );
    Ok(())
}
