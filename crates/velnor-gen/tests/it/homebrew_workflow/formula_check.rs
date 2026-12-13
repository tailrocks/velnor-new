// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};
use velnor_model::MISE_BINARIES;

use super::checks::{TestResult, steps_of};
use super::wiring::eval_bool;

const TAPS_DIR: &str = "/home/linuxbrew/.linuxbrew/Homebrew/Library/Taps";
const DETECT_WITH: &str = "${{ runner.temp }}/velnor-homebrew-detect.json";
const VERIFY_CMD: &str = "velnor-ci homebrew verify --gated=\"$GATED\" --gated-casks=\"$GATED_CASKS\" --stage-taps-under=\"$TAPS\" --detect-record=\"$DETECT_RECORD\"";
const DETECT_CMD: &str = "velnor-ci homebrew check-detected-versions --record=\"$DETECT_RECORD\"";
const APT_SATISFY_CMD: &str =
    "sudo apt-get satisfy --yes --no-install-recommends --no-remove \"$PACKAGES\"";
const PATH_CMD: &str = "echo \"/home/linuxbrew/.linuxbrew/bin\" >> \"$GITHUB_PATH\"";
const APT_CONDITION: &str = "${{ steps.verify.outputs.linux_packages != '' }}";
const DETECT_CONDITION: &str = "${{ steps.verify.outputs.detect_record != '' }}";

fn step_at<'a>(steps: &'a [Value], name: &str) -> Result<(usize, &'a Value), Box<dyn Error>> {
    steps
        .iter()
        .enumerate()
        .find(|(_, step)| step["name"].as_str() == Some(name))
        .ok_or_else(|| format!("missing step {name:?}").into())
}

fn step_prefix<'a>(steps: &'a [Value], prefix: &str) -> Result<(usize, &'a Value), Box<dyn Error>> {
    steps
        .iter()
        .enumerate()
        .find(|(_, step)| {
            step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with(prefix))
        })
        .ok_or_else(|| format!("missing step prefix {prefix:?}").into())
}

pub(super) fn assert_sample_check(
    text: &str,
    doc: &Value,
    expected_formulas: &[(&str, &[&str])],
    expect_apt: bool,
) -> TestResult {
    assert_workflow_header(text, doc)?;
    let steps = steps_of(doc, "formula-checks")?;
    assert_step_safety_and_tools(steps)?;
    let gated: Vec<&str> = expected_formulas.iter().map(|(name, _)| *name).collect();
    assert_verify_and_setup(steps, &gated.join(","), expect_apt)?;
    assert_formula_gates(steps, expected_formulas)?;
    Ok(())
}

fn assert_workflow_header(text: &str, doc: &Value) -> TestResult {
    assert!(!text.contains("tailrocks/homebrew"));
    assert!(!text.contains("jactionlint ignore"));
    assert_eq!(doc["name"], "Check formulas");
    assert_eq!(doc["on"], json!({ "pull_request": {} }));
    assert_eq!(doc["permissions"], json!({}));
    assert!(doc["env"].is_null());
    assert_eq!(
        doc["concurrency"],
        json!({
            "group": "formula-check-${{ github.event.pull_request.number }}",
            "cancel-in-progress": true,
        })
    );
    let jobs = doc["jobs"].as_object().ok_or("workflow has no jobs")?;
    let ids: Vec<&str> = jobs.keys().map(String::as_str).collect();
    assert_eq!(ids, ["formula-checks"]);
    let job = &jobs["formula-checks"];
    assert_eq!(job["name"], "Formula checks");
    assert_eq!(job["runs-on"], "ubuntu-26.04");
    assert_eq!(job["timeout-minutes"], 30);
    assert_eq!(
        job["permissions"],
        json!({ "contents": "read", "attestations": "read" })
    );
    assert_eq!(job["cache-mode"], "read");
    assert!(job.get("environment").is_none());
    assert!(job["env"].is_null());
    Ok(())
}

fn assert_step_safety_and_tools(steps: &[Value]) -> TestResult {
    let mut token_steps = Vec::new();
    for step in steps {
        let name = step["name"].as_str().ok_or("step has no name")?;
        if let Some(run) = step["run"].as_str() {
            assert!(!run.contains("${{"), "{name}: {run}");
            assert!(!run.contains("velnor-ci homebrew update"), "{name}: {run}");
            assert!(!run.contains("velnor-ci homebrew propose"), "{name}: {run}");
            assert!(
                !run.contains("ln ") && !run.contains("cp ") && !run.contains("mkdir "),
                "{name}: {run}"
            );
        }
        if step.to_string().contains("github.token") {
            token_steps.push((step["id"].as_str(), name));
        }
    }
    assert_eq!(token_steps, [(Some("verify"), "Verify the formulas")]);
    let (helper_idx, _) = step_prefix(steps, "Install velnor-ci ")?;
    let (gh_idx, gh) = step_prefix(steps, "Install gh@")?;
    let (checkout_idx, checkout) = step_at(steps, "Check out")?;
    let (verify_idx, _) = step_at(steps, "Verify the formulas")?;
    assert!(
        helper_idx < gh_idx && gh_idx < checkout_idx && checkout_idx < verify_idx,
        "{helper_idx}, {gh_idx}, {checkout_idx}, {verify_idx}"
    );
    assert_gh_pin(gh)?;
    assert_eq!(
        checkout["with"],
        json!({
            "ref": "${{ github.sha }}",
            "fetch-depth": 2,
            "persist-credentials": false,
        })
    );
    Ok(())
}

fn assert_gh_pin(gh: &Value) -> TestResult {
    assert!(
        gh["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("jdx/mise-action@"))
    );
    assert_eq!(gh["with"]["install_args"], "gh@2.104.0");
    assert_eq!(gh["with"]["cache"], json!(false));
    let version = gh["with"]["version"].as_str().ok_or("missing version")?;
    let binary = MISE_BINARIES
        .iter()
        .find(|binary| binary.version == version)
        .ok_or("pinned mise version missing from MISE_BINARIES")?;
    let (_, digest) = binary
        .sha256
        .iter()
        .find(|(platform, _)| *platform == "Linux-X64")
        .ok_or("missing Linux-X64 digest")?;
    assert_eq!(gh["with"]["sha256"], *digest);
    Ok(())
}

fn assert_verify_and_setup(steps: &[Value], gated: &str, expect_apt: bool) -> TestResult {
    let (verify_idx, verify) = step_at(steps, "Verify the formulas")?;
    assert_eq!(verify["id"], "verify");
    assert_eq!(
        verify["env"],
        json!({
            "GITHUB_TOKEN": "${{ github.token }}",
            "VELNOR_GH_VERSION": "2.104.0",
            "GATED": gated,
            "GATED_CASKS": "",
            "TAPS": TAPS_DIR,
            "DETECT_RECORD": DETECT_WITH,
        })
    );
    assert_eq!(verify["run"], VERIFY_CMD);
    let path_idx = assert_detection_step(steps, verify_idx)?;
    assert_apt_steps(steps, verify_idx, path_idx, expect_apt)
}

fn assert_detection_step(steps: &[Value], verify_idx: usize) -> Result<usize, Box<dyn Error>> {
    let (path_idx, path) = step_at(steps, "Put Homebrew on the PATH")?;
    assert_eq!(path["run"], PATH_CMD);
    let (detect_idx, detect) = step_at(steps, "Check the detected versions")?;
    assert!(verify_idx < path_idx && path_idx < detect_idx);
    assert_eq!(detect["if"], DETECT_CONDITION);
    assert!(eval_bool(
        DETECT_CONDITION,
        &[("steps.verify.outputs.detect_record", "/tmp/detect.json")]
    )?);
    assert!(!eval_bool(
        DETECT_CONDITION,
        &[("steps.verify.outputs.detect_record", "")]
    )?);
    assert_eq!(
        detect["env"],
        json!({
            "HOMEBREW_NO_AUTO_UPDATE": "1",
            "HOMEBREW_NO_ANALYTICS": "1",
            "DETECT_RECORD": "${{ steps.verify.outputs.detect_record }}",
        })
    );
    assert_eq!(detect["run"], DETECT_CMD);
    Ok(path_idx)
}

pub(super) fn assert_detection_step_contract(doc: &Value) -> TestResult {
    let steps = steps_of(doc, "formula-checks")?;
    let (verify_idx, verify) = step_at(steps, "Verify the formulas")?;
    assert_eq!(verify["env"]["DETECT_RECORD"], DETECT_WITH);
    let verify_run = verify["run"].as_str().ok_or("missing verify run")?;
    assert!(
        verify_run.contains("--detect-record=\"$DETECT_RECORD\""),
        "{verify_run}"
    );
    assert_detection_step(steps, verify_idx)?;
    Ok(())
}

fn assert_apt_steps(
    steps: &[Value],
    verify_idx: usize,
    path_idx: usize,
    expect_apt: bool,
) -> TestResult {
    if !expect_apt {
        assert!(step_at(steps, "Update the package index").is_err());
        assert!(step_at(steps, "Install the Linux packages").is_err());
        return Ok(());
    }
    let (update_idx, update) = step_at(steps, "Update the package index")?;
    let (install_idx, install) = step_at(steps, "Install the Linux packages")?;
    assert!(verify_idx < update_idx && update_idx < install_idx && install_idx < path_idx);
    assert_eq!(update["if"], APT_CONDITION);
    assert_eq!(update["run"], "sudo apt-get update");
    assert_eq!(install["if"], APT_CONDITION);
    assert_eq!(
        install["env"],
        json!({ "PACKAGES": "${{ steps.verify.outputs.linux_packages }}" })
    );
    assert_eq!(install["run"], APT_SATISFY_CMD);
    assert!(eval_bool(
        APT_CONDITION,
        &[("steps.verify.outputs.linux_packages", "libsecret-1-0")]
    )?);
    assert!(!eval_bool(
        APT_CONDITION,
        &[("steps.verify.outputs.linux_packages", "")]
    )?);
    Ok(())
}

pub(super) fn assert_formula_gates(
    steps: &[Value],
    formulas: &[(&str, &[&str])],
) -> TestResult {
    let (detect_idx, _) = step_at(steps, "Check the detected versions")?;
    let tail = &steps[detect_idx + 1..];
    let total_expected: usize = formulas.iter().map(|(_, peers)| 6 + peers.len()).sum();
    assert_eq!(tail.len(), total_expected);
    let mut cursor = 0;
    for (name, peers) in formulas {
        let len = 6 + peers.len();
        let group = &tail[cursor..cursor + len];
        cursor += len;
        let expected_if = format!("${{{{ steps.verify.outputs['formula-{name}'] == 'changed' }}}}");
        let expected_env = json!({
            "HOMEBREW_NO_AUTO_UPDATE": "1",
            "HOMEBREW_NO_ANALYTICS": "1",
            "TAP": "${{ steps.verify.outputs.tap }}",
        });
        let mut expected_steps = vec![(
            format!("Trust {name}"),
            format!("brew trust --formula \"$TAP/{name}\""),
        )];
        for peer in *peers {
            expected_steps.push((
                format!("Trust {peer} for {name}"),
                format!("brew trust --formula \"$TAP/{peer}\""),
            ));
        }
        expected_steps.extend([
            (
                format!("Style {name}"),
                format!("brew style --formula \"$TAP/{name}\""),
            ),
            (
                format!("Audit {name}"),
                format!("brew audit --strict --formula \"$TAP/{name}\""),
            ),
            (
                format!("Install {name}"),
                format!("brew install --formula \"$TAP/{name}\""),
            ),
            (format!("Test {name}"), format!("brew test \"$TAP/{name}\"")),
            (
                format!("Uninstall {name}"),
                format!("brew uninstall --formula \"$TAP/{name}\""),
            ),
        ]);
        for (step, (step_name, command)) in group.iter().zip(expected_steps) {
            assert_eq!(step["name"], step_name);
            assert_eq!(step["if"], expected_if);
            assert_eq!(step["env"], expected_env);
            assert_eq!(step["run"], command);
            if !command.starts_with("brew test ") {
                assert!(command.contains("--formula"), "{command}");
            }
        }
    }
    Ok(())
}

pub(super) fn assert_trust_order(doc: &Value, formulas: &[(&str, &[&str])]) -> TestResult {
    let steps = steps_of(doc, "formula-checks")?;
    let (verify_idx, _) = step_at(steps, "Verify the formulas")?;
    let (path_idx, _) = step_at(steps, "Put Homebrew on the PATH")?;
    let (detect_idx, _) = step_at(steps, "Check the detected versions")?;
    assert!(verify_idx < path_idx && path_idx < detect_idx);
    assert_formula_gates(steps, formulas)?;
    for (name, peers) in formulas {
        let mut positions = vec![step_at(steps, &format!("Trust {name}"))?.0];
        for peer in *peers {
            positions.push(step_at(steps, &format!("Trust {peer} for {name}"))?.0);
        }
        positions.extend([
            step_at(steps, &format!("Style {name}"))?.0,
            step_at(steps, &format!("Audit {name}"))?.0,
            step_at(steps, &format!("Install {name}"))?.0,
            step_at(steps, &format!("Test {name}"))?.0,
            step_at(steps, &format!("Uninstall {name}"))?.0,
        ]);
        assert!(positions[0] > detect_idx);
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "{name}: {positions:?}"
        );
    }
    Ok(())
}

pub(super) fn assert_bracket_gates(doc: &Value, name: &str) -> TestResult {
    let steps = steps_of(doc, "formula-checks")?;
    let expected_if = format!("${{{{ steps.verify.outputs['formula-{name}'] == 'changed' }}}}");
    for prefix in ["Trust", "Style", "Audit", "Install", "Test", "Uninstall"] {
        let (_, step) = step_at(steps, &format!("{prefix} {name}"))?;
        let condition = step["if"].as_str().ok_or("gate step has no if")?;
        assert_eq!(condition, expected_if);
        let key = format!("steps.verify.outputs.formula-{name}");
        assert!(eval_bool(condition, &[(&key, "changed")])?);
        assert!(!eval_bool(condition, &[(&key, "")])?);
        assert!(!eval_bool(condition, &[(&key, "unchanged")])?);
    }
    Ok(())
}

pub(super) fn assert_partial_change_conditions(doc: &Value) -> TestResult {
    let vars = [
        ("steps.verify.outputs.formula-widget", "changed"),
        ("steps.verify.outputs.formula-gadget", ""),
        ("steps.verify.outputs.formula-widget-2", ""),
    ];
    for step in steps_of(doc, "formula-checks")? {
        let name = step["name"].as_str().unwrap_or_default();
        if name.ends_with(" widget") {
            let condition = step["if"].as_str().ok_or("missing widget if")?;
            assert!(eval_bool(condition, &vars)?);
        } else if name.ends_with(" gadget") {
            let condition = step["if"].as_str().ok_or("missing gadget if")?;
            assert!(!eval_bool(condition, &vars)?);
        }
    }
    Ok(())
}

pub(super) fn assert_tap_named_formula(text: &str, doc: &Value) -> TestResult {
    assert_sample_check(text, doc, &[("tap", &[])], false)?;
    let steps = steps_of(doc, "formula-checks")?;
    for prefix in ["Trust", "Style", "Audit", "Install", "Test", "Uninstall"] {
        let (_, gate) = step_at(steps, &format!("{prefix} tap"))?;
        let condition = gate["if"].as_str().ok_or("missing if")?;
        assert_eq!(
            condition,
            "${{ steps.verify.outputs['formula-tap'] == 'changed' }}"
        );
        assert_eq!(gate["env"]["TAP"], "${{ steps.verify.outputs.tap }}");
        assert!(!eval_bool(
            condition,
            &[
                ("steps.verify.outputs.formula-tap", ""),
                ("steps.verify.outputs.tap", "changed"),
            ]
        )?);
        assert!(eval_bool(
            condition,
            &[
                ("steps.verify.outputs.formula-tap", "changed"),
                ("steps.verify.outputs.tap", "acme/tap"),
            ]
        )?);
    }
    Ok(())
}
