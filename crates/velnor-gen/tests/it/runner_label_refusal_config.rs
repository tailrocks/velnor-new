// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use velnor_model::{RepoPath, RepoView};
use velnor_rust::LOCK_PATH;

use crate::declared_fixture::JOB;
use crate::facts::TestResult;
use crate::image_runner_gate::repin;
use crate::image_workflow::edited;
use crate::pipeline::{pin_helper, view, workflow};
use crate::release_fixture::{LOCK, release_view};

const SCALE_SET: &str = "ubuntu-26.04-scale-set";
const BELOW: &str = "0.1.123";
const AT: &str = "0.1.125";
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

fn real_hosted_retired() -> Vec<String> {
    ["latest", "24.04", "24.04-arm", "22.04", "22.04-arm"]
        .map(|suffix| format!("ubuntu-{suffix}"))
        .to_vec()
}

fn not_hosted_by_github() -> Vec<String> {
    ["25.10", "99.99", "20.04", "20.04-arm", "18.04-arm"]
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

fn generate(pin: &str, config: &str) -> Result<String, String> {
    let mut repo: RepoView = view(&["Cargo.toml", "tools/Cargo.toml"], Some(config.as_bytes()))
        .map_err(|error| error.to_string())?;
    pin_helper(&mut repo, pin).map_err(|error| error.to_string())?;
    workflow(&repo).map_err(|error| error.to_string())
}

fn declared_workflow(header: &str, on: &str, jobs: &str) -> String {
    format!("[[workflow]]\nfile = \"checks\"\nname = \"CI\"\n{header}\n{on}\n{jobs}\n")
}

fn declared_config(key: &str, label: &str) -> String {
    let pair = |hosted: &str, scale_set: &str| {
        format!(
            "[[workflow]]\nfile = \"checks\"\nname = \"CI\"\nhosted_runner = \"{hosted}\"\nscale_set_runner = \"{scale_set}\"\nfork_runner = \"ubuntu-26.04\"\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.on.workflow_dispatch.input]]\nname = \"mode\"\ntype = \"choice\"\noptions = [\"both\", \"js\"]\ndefault = \"both\"\n\n[[workflow.case]]\nid = \"js\"\ntitle = \"JavaScript\"\n\n[[workflow.case.step]]\nname = \"Run\"\nrun = \"echo js\"\n"
        )
    };
    match key {
        "runner" => declared_workflow(
            &format!("runner = \"{label}\"\nhosted = true"),
            DISPATCH,
            JOB,
        ),
        "fork_runner" => declared_workflow(
            &format!("runner = \"velnor-box\"\nfork_runner = \"{label}\""),
            PULL_REQUEST,
            JOB,
        ),
        "trusted_runner" => declared_workflow(
            &format!("runner = \"velnor-box\"\ntrusted_runner = \"{label}\""),
            DISPATCH,
            JOB,
        ),
        "job runner" => declared_workflow(
            "",
            DISPATCH,
            &format!(
                "\n[[workflow.job]]\nid = \"check\"\nrunner = \"{label}\"\nhosted = true\n\n{STEP}"
            ),
        ),
        "hosted_runner" => pair(label, "velnor-box"),
        "scale_set_runner" => pair("ubuntu-26.04", label),
        _ => declared_workflow(
            "",
            PULL_REQUEST,
            &format!(
                "\n[[workflow.job]]\nid = \"build\"\nrunner = \"${{{{ matrix.runner }}}}\"\nrunner_labels = {{ \"{label}\" = true }}\n\n[workflow.job.matrix]\naxes = {{ runner = [\"{label}\"] }}\n\n{STEP}"
            ),
        ),
    }
}

fn render_declared(pin: &str, config: &str) -> Result<String, String> {
    let mut repo = release_view(&[], None).map_err(|error| error.to_string())?;
    repo.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", pin).into_bytes());
    repo.files.insert(
        RepoPath::new(".velnor/workflows.toml").map_err(|error| error.to_string())?,
        config.as_bytes().to_vec(),
    );
    let mut files = expected_files(&repo).map_err(|error| error.to_string())?;
    let path = RepoPath::new(".github/workflows/checks.yml").map_err(|error| error.to_string())?;
    files.remove(&path).ok_or_else(|| "checks.yml not rendered".to_owned())
}

fn image_view(pin: &str, key: &str, label: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = edited("image-plain", |text| match key {
        "control_runner" => text.replace(
            "attestations = false\n",
            &format!("attestations = false\ncontrol_runner = \"{label}\"\n"),
        ),
        _ => text.replace(
            "publish_runner = \"ubuntu-26.04-scale-set-publish\"",
            &format!("publish_runner = \"{label}\""),
        ),
    })?;
    repin(&mut view, pin)?;
    Ok(view)
}

#[test]
fn a_current_label_generates_at_every_rust_ci_key_at_both_pins() -> TestResult {
    for pin in [BELOW, AT] {
        for (key, positive) in RUST_CI_KEYS {
            generate(pin, &rust_ci(key, positive)).map_err(|error| format!("{pin} {key}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn a_retired_label_is_refused_at_every_rust_ci_key_at_both_pins() -> TestResult {
    for pin in [BELOW, AT] {
        for (key, _) in RUST_CI_KEYS {
            for label in retired() {
                let message = generate(pin, &rust_ci(key, &label))
                    .err()
                    .ok_or_else(|| format!("{pin} {key} {label}: accepted"))?;
                assert_refusal(&message, &label, &format!("{pin} {key}"));
            }
        }
    }
    Ok(())
}

#[test]
fn a_current_label_renders_at_every_workflows_toml_key_at_both_pins() -> TestResult {
    for pin in [BELOW, AT] {
        for (key, positive) in WORKFLOW_KEYS {
            render_declared(pin, &declared_config(key, positive))
                .map_err(|error| format!("{pin} {key}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn below_the_gate_a_workflows_toml_key_keeps_a_retired_label() -> TestResult {
    for (key, _) in WORKFLOW_KEYS
        .iter()
        .filter(|(key, _)| *key != "trusted_runner")
    {
        for label in real_hosted_retired() {
            let text = render_declared(BELOW, &declared_config(key, &label))
                .map_err(|error| format!("{key} {label}: {error}"))?;
            assert!(text.contains(&label), "{key} {label}: {text}");
        }
    }
    Ok(())
}

#[test]
fn below_the_gate_a_trusted_pool_label_that_looks_hosted_is_refused_for_that_reason_not_ours() -> TestResult {
    for key in ["trusted_runner"] {
        for label in retired() {
            let message = render_declared(BELOW, &declared_config(key, &label))
                .err()
                .ok_or_else(|| format!("{key} {label}: accepted"))?;
            assert!(!message.contains("use \"ubuntu-26.04"), "{key} {label}: {message}");
        }
    }
    Ok(())
}

#[test]
fn at_the_gate_a_retired_workflows_toml_label_is_refused_with_the_exact_recommendation()
-> TestResult {
    for (key, _) in WORKFLOW_KEYS {
        for label in retired() {
            let message = render_declared(AT, &declared_config(key, &label))
                .err()
                .ok_or_else(|| format!("{key} {label}: accepted"))?;
            assert_refusal(&message, &label, key);
        }
    }
    Ok(())
}

#[test]
fn a_fork_runner_that_github_does_not_host_is_refused_at_both_pins() -> TestResult {
    for pin in [BELOW, AT] {
        for label in not_hosted_by_github() {
            let declared = render_declared(pin, &declared_config("fork_runner", &label))
                .err()
                .ok_or_else(|| format!("{pin} workflows.toml fork_runner {label}: accepted"))?;
            assert!(
                declared.contains(&label),
                "{pin} workflows.toml fork_runner {label}: {declared}"
            );
            let configured = generate(pin, &rust_ci("fork_runner", &label))
                .err()
                .ok_or_else(|| format!("{pin} rust-ci.toml fork_runner {label}: accepted"))?;
            assert!(
                configured.contains(&label),
                "{pin} rust-ci.toml fork_runner {label}: {configured}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_current_label_generates_at_every_image_runner_key_at_both_pins() -> TestResult {
    for pin in [BELOW, AT] {
        for (key, positive) in IMAGE_KEYS {
            expected_files(&image_view(pin, key, positive)?)
                .map_err(|error| format!("{pin} {key}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn a_retired_label_is_refused_at_every_image_runner_key_at_both_pins() -> TestResult {
    for pin in [BELOW, AT] {
        for (key, _) in IMAGE_KEYS {
            for label in retired() {
                let message = expected_files(&image_view(pin, key, &label)?)
                    .err()
                    .ok_or_else(|| format!("{pin} {key} {label}: accepted"))?
                    .to_string();
                assert_refusal(&message, &label, &format!("{pin} {key}"));
            }
        }
    }
    Ok(())
}
