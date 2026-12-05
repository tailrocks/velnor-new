// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;

use crate::declared_fixture::{JOB, refusal, rendered, workflow as declared};
use crate::facts::TestResult;
use crate::image_workflow::edited;
use crate::pipeline::{pin_helper, view, workflow};

const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const HELPER: &str = "0.1.123";
const MIRROR: &str = "[crates_mirror]\nrunner = '{label}'\nregistry = 'sparse+https://m.example/index/'\ncainfo = '/ca.pem'\n";
const DISPATCH: &str = "[workflow.on.workflow_dispatch]\n";
const PULL_REQUEST: &str = "[workflow.on.pull_request]\ntypes = [\"opened\"]\n";
const STEP: &str = "[[workflow.job.step]]\nname = \"Run\"\nrun = \"echo ok\"\n";

const RUST_CI_KEYS: [(&str, &str); 6] = [
    ("runner", "ubuntu-26.04"),
    ("fork_runner", "ubuntu-26.04"),
    ("trusted_runner", "ubuntu-26.04-scale-set-trusted"),
    ("crates_mirror.runner", "mirror-box"),
    ("test_groups.runner", "ubuntu-26.04"),
    ("test_lane.runner", "ubuntu-26.04"),
];

const WORKFLOW_KEYS: [(&str, &str); 7] = [
    ("runner", "ubuntu-26.04"),
    ("fork_runner", "ubuntu-26.04"),
    ("trusted_runner", "velnor-box-trusted"),
    ("job runner", "ubuntu-26.04"),
    ("hosted_runner", "ubuntu-26.04"),
    ("scale_set_runner", "velnor-box"),
    ("matrix runner_labels", "ubuntu-26.04"),
];

const IMAGE_KEYS: [(&str, &str); 2] = [
    ("control_runner", "ubuntu-slim"),
    ("publish_runner", "ubuntu-26.04-scale-set-other-publish"),
];

fn retired() -> Vec<String> {
    ["latest", "24.04", "24.04-arm", "22.04", "20.04", "18.04-arm"]
        .map(|suffix| format!("ubuntu-{suffix}"))
        .to_vec()
}

fn assert_refusal(message: &str, label: &str, context: &str) {
    let (wanted, other) = if label.ends_with("-arm") {
        ("use \"ubuntu-26.04-arm\"", "use \"ubuntu-26.04\"")
    } else {
        ("use \"ubuntu-26.04\"", "use \"ubuntu-26.04-arm\"")
    };
    assert!(message.contains(label), "{context} {label}: {message}");
    assert!(message.contains(wanted), "{context} {label}: {message}");
    assert!(!message.contains(other), "{context} {label}: {message}");
}

fn rust_ci(key: &str, label: &str) -> String {
    match key {
        "runner" => format!("runner = '{label}'\nhosted = true\n"),
        "fork_runner" => format!("runner = '{SCALE_SET}'\nfork_runner = '{label}'\n"),
        "trusted_runner" => format!("runner = '{SCALE_SET}'\ntrusted_runner = '{label}'\n"),
        "crates_mirror.runner" => MIRROR.replace("{label}", label),
        "test_groups.runner" => format!(
            "[[test_groups]]\nname = 'slow'\nroot = '.'\nfilter = 'test(~slow)'\nrunner = '{label}'\nhosted = true\n"
        ),
        _ => format!(
            "[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\npackages = ['package-0']\nfilter = 'test(~local::)'\njob = 'parallel'\nrunner = '{label}'\nhosted = true\nneeds = ['docker']\n"
        ),
    }
}

fn generate(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut repo = view(
        &["Cargo.toml", "tools/Cargo.toml"],
        Some(config.as_bytes()),
    )?;
    pin_helper(&mut repo, HELPER)?;
    Ok(workflow(&repo)?)
}

fn generate_refused(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut repo = view(
        &["Cargo.toml", "tools/Cargo.toml"],
        Some(config.as_bytes()),
    )?;
    pin_helper(&mut repo, HELPER)?;
    Ok(workflow(&repo)
        .err()
        .ok_or_else(|| format!("accepted: {config}"))?
        .to_string())
}

#[test]
fn a_current_label_generates_at_every_rust_ci_key() -> TestResult {
    for (key, positive) in RUST_CI_KEYS {
        generate(&rust_ci(key, positive)).map_err(|error| format!("{key}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_retired_label_is_refused_at_every_rust_ci_key_with_the_exact_recommendation() -> TestResult {
    for (key, _) in RUST_CI_KEYS {
        for label in retired() {
            let message = generate_refused(&rust_ci(key, &label))?;
            assert_refusal(&message, &label, key);
        }
    }
    Ok(())
}

fn declared_config(key: &str, label: &str) -> String {
    let pair = |hosted: &str, scale_set: &str| {
        format!(
            "[[workflow]]\nfile = \"checks\"\nname = \"CI\"\nhosted_runner = \"{hosted}\"\nscale_set_runner = \"{scale_set}\"\nfork_runner = \"ubuntu-26.04\"\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.on.workflow_dispatch.input]]\nname = \"mode\"\ntype = \"choice\"\noptions = [\"both\", \"js\"]\ndefault = \"both\"\n\n[[workflow.case]]\nid = \"js\"\ntitle = \"JavaScript\"\n\n[[workflow.case.step]]\nname = \"Run\"\nrun = \"echo js\"\n"
        )
    };
    match key {
        "runner" => declared(&format!("runner = \"{label}\"\nhosted = true"), DISPATCH, JOB),
        "fork_runner" => declared(
            &format!("runner = \"velnor-box\"\nfork_runner = \"{label}\""),
            PULL_REQUEST,
            JOB,
        ),
        "trusted_runner" => declared(
            &format!("runner = \"velnor-box\"\ntrusted_runner = \"{label}\""),
            DISPATCH,
            JOB,
        ),
        "job runner" => declared(
            "",
            DISPATCH,
            &format!(
                "\n[[workflow.job]]\nid = \"check\"\nrunner = \"{label}\"\nhosted = true\n\n{STEP}"
            ),
        ),
        "hosted_runner" => pair(label, "velnor-box"),
        "scale_set_runner" => pair("ubuntu-26.04", label),
        _ => declared(
            "",
            PULL_REQUEST,
            &format!(
                "\n[[workflow.job]]\nid = \"build\"\nrunner = \"${{{{ matrix.runner }}}}\"\nrunner_labels = {{ \"{label}\" = true }}\n\n[workflow.job.matrix]\naxes = {{ runner = [\"{label}\"] }}\n\n{STEP}"
            ),
        ),
    }
}

#[test]
fn a_current_label_renders_at_every_workflows_toml_key() -> TestResult {
    for (key, positive) in WORKFLOW_KEYS {
        rendered(&declared_config(key, positive)).map_err(|error| format!("{key}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_retired_label_is_refused_at_every_workflows_toml_key_with_the_exact_recommendation()
-> TestResult {
    for (key, _) in WORKFLOW_KEYS {
        for label in retired() {
            let message = refusal(&declared_config(key, &label))?;
            assert_refusal(&message, &label, key);
        }
    }
    Ok(())
}

fn image_config(key: &str, label: &str) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    edited("image-plain", |text| match key {
        "control_runner" => text.replace(
            "attestations = false\n",
            &format!("attestations = false\ncontrol_runner = \"{label}\"\n"),
        ),
        _ => text.replace(
            "publish_runner = \"ubuntu-26.04-scale-set-publish\"",
            &format!("publish_runner = \"{label}\""),
        ),
    })
}

#[test]
fn a_current_label_generates_at_every_image_runner_key() -> TestResult {
    for (key, positive) in IMAGE_KEYS {
        expected_files(&image_config(key, positive)?).map_err(|error| format!("{key}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_retired_label_is_refused_at_every_image_runner_key_with_the_exact_recommendation()
-> TestResult {
    for (key, _) in IMAGE_KEYS {
        for label in retired() {
            let message = expected_files(&image_config(key, &label)?)
                .err()
                .ok_or_else(|| format!("accepted: {key} {label}"))?
                .to_string();
            assert_refusal(&message, &label, key);
        }
    }
    Ok(())
}
