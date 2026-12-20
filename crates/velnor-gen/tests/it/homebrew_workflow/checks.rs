// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};

pub(super) type TestResult = Result<(), Box<dyn Error>>;

const SETUP_VELNOR: &str =
    "tailrocks/velnor-new/actions/setup-velnor@4652dfef59d5f2a3e2a8e963067e4df98aa0bafd";
const MISE: &str = "jdx/mise-action@7e2b3c3d1450331892809a84e22e30e3f52c1e92";
const CHECKOUT: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
const UPLOAD_ARTIFACT: &str = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";
const DOWNLOAD_ARTIFACT: &str =
    "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333";
const BOTH_CMD: &str = "velnor-ci homebrew update --formula=\"$FORMULA\" --cask=\"$CASK\"";
const UPDATE_CMD: &str = "velnor-ci homebrew update --formula=\"$FORMULA\" --tag=\"$TAG\" --candidate-dir=\"$RUNNER_TEMP/velnor-homebrew-candidate\"";
const UPDATE_CASK_CMD: &str = "velnor-ci homebrew update --cask=\"$CASK\" --tag=\"$TAG\" --candidate-dir=\"$RUNNER_TEMP/velnor-homebrew-candidate\"";
const MINT_CMD: &str = "velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPO\" --permission=contents:write --permission=pull_requests:write";
const PROPOSE_CMD: &str =
    "velnor-ci homebrew propose --candidate-dir=\"$RUNNER_TEMP/velnor-homebrew-candidate\"";
pub(super) const STATE_CMD: &str = "gh api \"repos/$GITHUB_REPOSITORY/actions/workflows/update-formula.yml\" --jq '\"state=\\(.state)\"' >> \"$GITHUB_OUTPUT\"";
pub(super) const ENABLE_CMD: &str =
    "gh api --method PUT \"repos/$GITHUB_REPOSITORY/actions/workflows/update-formula.yml/enable\"";

pub(super) fn steps_of<'a>(doc: &'a Value, job: &str) -> Result<&'a [Value], Box<dyn Error>> {
    doc["jobs"][job]["steps"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{job} has no steps").into())
}

pub(super) fn assert_permissions_and_environments(doc: &Value) -> TestResult {
    assert_eq!(doc["permissions"], json!({}));
    let jobs = doc["jobs"].as_object().ok_or("workflow has no jobs")?;
    let mut ids: Vec<&str> = jobs.keys().map(String::as_str).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["keep-alive", "propose", "update"]);
    assert_eq!(
        jobs["update"]["permissions"],
        json!({ "contents": "read", "attestations": "read" })
    );
    assert_eq!(
        jobs["propose"]["permissions"],
        json!({ "contents": "read" })
    );
    assert_eq!(
        jobs["keep-alive"]["permissions"],
        json!({ "actions": "write" })
    );
    assert!(jobs["update"].get("environment").is_none());
    assert_eq!(jobs["propose"]["environment"], json!("tap-bot"));
    assert!(jobs["keep-alive"].get("environment").is_none());
    for (id, job) in jobs {
        for scope in ["contents", "pull-requests"] {
            assert_ne!(
                job["permissions"][scope].as_str(),
                Some("write"),
                "{id} has {scope}: write"
            );
        }
    }
    Ok(())
}

type ExpectedStep<'a> = (&'a str, Option<&'static str>, Option<&'static str>);

pub(super) fn assert_exact_steps(doc: &Value, helper_version: &str) -> TestResult {
    let install_velnor = format!("Install velnor-ci {helper_version}");
    let expected: [(&str, &[ExpectedStep<'_>]); 3] = [
        (
            "update",
            &[
                (
                    "Check the dispatch ref",
                    None,
                    Some("test \"$GITHUB_REF\" = \"refs/heads/$DEFAULT_BRANCH\""),
                ),
                (install_velnor.as_str(), Some(SETUP_VELNOR), None),
                ("Install gh@2.104.0", Some(MISE), None),
                ("Check out", Some(CHECKOUT), None),
                ("Refuse both formula and cask", None, Some(BOTH_CMD)),
                ("Update the formulas", None, Some(UPDATE_CMD)),
                ("Update the casks", None, Some(UPDATE_CASK_CMD)),
                ("Upload the formulas", Some(UPLOAD_ARTIFACT), None),
                (
                    "Check the artifact id",
                    None,
                    Some("test -n \"$ARTIFACT_ID\""),
                ),
            ],
        ),
        (
            "propose",
            &[
                (install_velnor.as_str(), Some(SETUP_VELNOR), None),
                ("Check out", Some(CHECKOUT), None),
                ("Download the formulas", Some(DOWNLOAD_ARTIFACT), None),
                ("Create the tap bot token", None, Some(MINT_CMD)),
                ("Propose the formulas", None, Some(PROPOSE_CMD)),
                (
                    "Revoke the release App token",
                    None,
                    Some("velnor-ci revoke-token"),
                ),
            ],
        ),
        (
            "keep-alive",
            &[
                ("Read the workflow state", None, Some(STATE_CMD)),
                ("Keep the schedule alive", None, Some(ENABLE_CMD)),
            ],
        ),
    ];
    for (job, wanted) in expected {
        let actual: Vec<_> = steps_of(doc, job)?
            .iter()
            .map(|step| {
                (
                    step["name"].as_str().unwrap_or_default(),
                    step["uses"].as_str(),
                    step["run"].as_str(),
                )
            })
            .collect();
        assert_eq!(actual, wanted, "{job}");
    }
    Ok(())
}

pub(super) fn assert_token_and_secret_placement(doc: &Value) -> TestResult {
    assert!(doc["env"].is_null());
    let jobs = doc["jobs"].as_object().ok_or("workflow has no jobs")?;
    let mut github_tokens = Vec::new();
    let mut secrets = Vec::new();
    let mut app_tokens = Vec::new();
    let mut homebrew_updates = Vec::new();
    for (id, job) in jobs {
        assert!(job["env"].is_null(), "{id} has job-level env");
        let outputs = job["outputs"].to_string();
        assert!(
            !outputs.contains("secrets.") && !outputs.contains("github.token"),
            "{id}"
        );
        for step in steps_of(doc, id)? {
            let name = step["name"].as_str().ok_or("step has no name")?;
            if id == "propose" {
                assert!(
                    !step["uses"]
                        .as_str()
                        .is_some_and(|u| u.starts_with("jdx/mise-action")),
                    "{id}/{name} uses mise-action"
                );
            }
            if let Some(run) = step["run"].as_str() {
                assert!(!run.contains("${{"), "{id}/{name}: {run}");
                assert!(
                    !run.starts_with("brew ") && run != "brew" && !run.contains(" brew "),
                    "{id}/{name} runs brew: {run}"
                );
                if run.contains("velnor-ci homebrew update") {
                    homebrew_updates.push(id.as_str());
                }
                if id == "propose" {
                    assert!(
                        !run.starts_with("gh ") && run != "gh" && !run.starts_with("./"),
                        "{id}/{name} runs unexpected executable: {run}"
                    );
                }
            }
            let rendered = step.to_string();
            if rendered.contains("github.token") {
                github_tokens.push((id.as_str(), name));
            }
            if rendered.contains("secrets.") {
                secrets.push((id.as_str(), name));
            }
            if rendered.contains("steps.app.outputs.token") {
                app_tokens.push((id.as_str(), name));
            }
        }
    }
    assert_eq!(
        github_tokens,
        [
            ("keep-alive", "Read the workflow state"),
            ("keep-alive", "Keep the schedule alive"),
            ("update", "Update the formulas"),
            ("update", "Update the casks"),
        ]
    );
    assert_eq!(secrets, [("propose", "Create the tap bot token")]);
    assert_eq!(
        app_tokens,
        [
            ("propose", "Propose the formulas"),
            ("propose", "Revoke the release App token"),
        ]
    );
    assert_eq!(homebrew_updates, ["update", "update", "update"]);
    Ok(())
}

pub(super) fn assert_long_gated_and_mixed_case(
    text: &str,
    doc: &Value,
    expected_names: &[String],
) -> TestResult {
    assert!(
        !text.contains("Acme"),
        "mixed-case repo leaked into workflow"
    );
    let steps = steps_of(doc, "formula-checks")?;
    let verify = steps
        .iter()
        .find(|step| step["name"] == "Verify the formulas")
        .ok_or("missing Verify the formulas")?;
    let gated = verify["env"]["GATED"].as_str().ok_or("missing GATED")?;
    assert!(gated.len() > 2_000, "len={}", gated.len());
    assert_eq!(gated, expected_names.join(","));
    let run = verify["run"].as_str().ok_or("missing run")?;
    assert!(run.len() <= 2_000);
    assert!(run.contains("--gated=\"$GATED\""));
    Ok(())
}
