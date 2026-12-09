// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;
use velnor_gen::expected_traced;
use velnor_render::IMAGE_BUILDKIT;

use crate::facts::TestResult;
use crate::golden::{load, sample_dirs, samples};
use crate::release_token_argv::program_refusal;
use crate::release_token_env::{env_refusal, is_helper_integrity_step};
use crate::release_token_pin::{mints, rendered_of, steps};

const SETUP_VELNOR: &str = "tailrocks/velnor-new/actions/setup-velnor";
const BUILDX: &str = "docker/setup-buildx-action";

const ALLOWED_USES: [(&str, &[&str]); 10] = [
    (SETUP_VELNOR, &["version", "sha256-linux-x64", "sha256-linux-arm64", "sha256-macos-arm64"]),
    ("docker/login-action", &["registry", "username", "password"]),
    (BUILDX, &["driver-opts"]),
    ("actions/attest-build-provenance", &["subject-path", "subject-digest", "subject-name", "push-to-registry"]),
    ("actions/create-github-app-token", &[]),
    ("actions/cache/restore", &["path", "key", "restore-keys", "enableCrossOsArchive", "fail-on-cache-miss", "lookup-only"]),
    ("actions/cache/save", &["path", "key", "enableCrossOsArchive"]),
    ("actions/upload-artifact", &["name", "path", "if-no-files-found", "retention-days", "overwrite", "compression-level"]),
    ("actions/download-artifact", &["name", "path", "pattern", "merge-multiple"]),
    ("actions/checkout", &["persist-credentials", "fetch-depth", "ref", "path"]),
];

fn with_keys(step: &Value) -> Vec<&str> {
    step["with"].as_object().into_iter().flatten().map(|(key, _)| key.as_str()).collect()
}

pub(crate) fn uses_offence(step: &Value) -> Option<&'static str> {
    let uses = step["uses"].as_str()?;
    let action = uses.split('@').next().unwrap_or_default();
    let Some((_, inputs)) = ALLOWED_USES.iter().find(|(name, _)| *name == action) else {
        return Some("an action that is not on the list");
    };
    if !with_keys(step).iter().all(|key| inputs.contains(key)) {
        return Some("an input the renderer does not emit");
    }
    match action {
        "actions/checkout" if step["with"]["persist-credentials"] != false => Some("a checkout that keeps credentials"),
        BUILDX if step["with"]["driver-opts"] != Value::String(format!("image={IMAGE_BUILDKIT}")) => {
            Some("a builder that is not the rendered one")
        }
        _ => None,
    }
}

fn run_offence(step: &Value) -> Option<String> {
    if is_helper_integrity_step(step) {
        return None;
    }
    let run = step["run"].as_str()?;
    program_refusal(run).or_else(|| env_refusal(run))
}

pub(crate) fn pre_mint_offence(step: &Value) -> Option<String> {
    uses_offence(step).map(str::to_owned).or_else(|| run_offence(step))
}

#[test]
fn the_pre_mint_steps_of_every_token_job_of_every_sample_are_on_the_allowlists() -> TestResult {
    let mut checked = 0;
    let mut offences = BTreeSet::new();
    for sample in sample_dirs(&samples())? {
        let generated = expected_traced(&load(&sample)?)?;
        for path in generated.trusted.keys() {
            let rendered = rendered_of(&generated, path)?;
            for (id, job) in rendered.workflow["jobs"].as_object().into_iter().flatten() {
                let list = steps(job);
                let Some(first) = list.iter().position(mints) else { continue };
                for step in &list[..first] {
                    checked += 1;
                    if let Some(found) = pre_mint_offence(step) {
                        offences.insert(format!("{path:?} {id}: {found}: {}", step["name"]));
                    }
                }
            }
        }
    }
    assert_eq!(offences, BTreeSet::new());
    assert!(checked >= 300, "{checked}");
    Ok(())
}

#[test]
fn the_uses_rule_is_an_allowlist_of_action_and_inputs() {
    let step = |uses: &str, with: Value| serde_json::json!({"uses": uses, "with": with});
    let checkout = |keep: Value| step("actions/checkout@abc", serde_json::json!({"persist-credentials": keep}));
    assert_eq!(uses_offence(&checkout(false.into())), None);
    assert_eq!(uses_offence(&checkout(true.into())), Some("a checkout that keeps credentials"));
    assert_eq!(uses_offence(&step("actions/checkout@abc", Value::Null)), Some("a checkout that keeps credentials"));
    let buildx = |opts: String| step(&format!("{BUILDX}@abc"), serde_json::json!({"driver-opts": opts}));
    assert_eq!(uses_offence(&buildx(format!("image={IMAGE_BUILDKIT}"))), None);
    assert!(uses_offence(&buildx("image=attacker/buildkit".to_owned())).is_some());
    assert!(uses_offence(&step(&format!("{BUILDX}@abc"), serde_json::json!({"buildkitd-config": "repo/buildkitd.toml"}))).is_some());
    for action in ["jdx/mr-boxington-action", "jdx/mise-action", "docker/build-push-action", "actions/github-script", "./local", "docker://alpine:3", "Actions/Checkout", "actions/checkout/../evil"] {
        assert_eq!(uses_offence(&step(&format!("{action}@abc"), Value::Null)), Some("an action that is not on the list"), "{action}");
    }
    assert_eq!(uses_offence(&step("actions/checkout@abc", serde_json::json!({"persist-credentials": false, "repository": "attacker/x"}))), Some("an input the renderer does not emit"));
    assert_eq!(uses_offence(&step("actions/checkout@abc", serde_json::json!({"persist-credentials": false, "submodules": "recursive"}))), Some("an input the renderer does not emit"));
    assert_eq!(uses_offence(&serde_json::json!({"run": "true"})), None);
}
