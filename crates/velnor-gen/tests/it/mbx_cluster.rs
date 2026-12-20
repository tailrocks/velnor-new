// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value as Json;
use velnor_gen::GenerateError;
use velnor_model::RepoPath;
use velnor_rust::{DetectError, Reason};
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::facts::TestResult;
use crate::job_trust_boundary::{exception_verdict, violations};
use crate::job_trust_boundary_credential::write_job_violations;
use crate::job_trust_boundary_exceptions::{Class, found_jobs, listed_and_allowed};
use crate::pipeline::{pin_helper, view, workflow};
use crate::pr_ci_sim::{pull, simulate, state};
use crate::yaml_tree::document;

const ON: &[u8] = b"[cache]\nmbx_remote = \"cluster\"\n";
const GRANT: &str = "mbx-grant";
const REDEEM: &str = "Use the cluster mbx cache";
const LAUNCHER: &str = "Install the released helper launcher";
const FIRST: &str = "0.1.135";
const SHAPES: [&str; 2] = ["", "shape = 'groups'\n"];
const GIT_LOCK: &[u8] = b"version = 4\n\n[[package]]\nname = \"shared-lib\"\nversion = \"0.1.0\"\nsource = \"git+https://github.com/example/shared-lib?branch=main#0123456789abcdef\"\n";

fn config(shape: &str) -> Vec<u8> {
    [shape.as_bytes(), ON].concat()
}

fn generated(config: Option<&[u8]>, helper: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut repo = view(&["Cargo.toml"], config)?;
    pin_helper(&mut repo, helper)?;
    workflow(&repo)
}

fn jobs(config: Option<&[u8]>) -> Result<Json, Box<dyn std::error::Error>> {
    Ok(document(&generated(config, FIRST)?)?["jobs"].clone())
}

fn steps(job: &Json) -> &[Json] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

fn redeem_step(job: &Json) -> Option<&Json> {
    steps(job).iter().find(|step| step["name"] == REDEEM)
}

fn needs_grant(job: &Json) -> bool {
    job["needs"]
        .as_array()
        .is_some_and(|needs| needs.iter().any(|need| need == GRANT))
}

fn ids(jobs: &Json, keep: impl Fn(&Json) -> bool) -> BTreeSet<String> {
    jobs.as_object()
        .into_iter()
        .flatten()
        .filter(|(_, job)| keep(job))
        .map(|(id, _)| id.clone())
        .collect()
}

fn context(
    runner: &'static str,
    ticket: &'static str,
    event: &'static str,
    head: &'static str,
) -> impl Fn(&str) -> Result<Value, String> {
    move |path: &str| {
        Ok(Value::Str(
            match path {
                "runner.environment" => runner,
                "needs.mbx-grant.outputs.ticket" => ticket,
                "github.event_name" => event,
                "github.repository" => "owner/repo",
                "github.event.pull_request.head.repo.full_name" => head,
                "steps.plan.outcome" => "success",
                "steps.plan.outputs.rust_root_mode" => "some",
                other => return Err(format!("unexpected context {other}")),
            }
            .to_owned(),
        ))
    }
}

fn count(text: &str, needles: &[&str]) -> usize {
    needles
        .iter()
        .map(|needle| text.matches(needle).count())
        .sum()
}

#[test]
fn id_token_write_is_held_by_the_grant_job_alone_and_the_trust_boundary_holds() -> TestResult {
    for shape in SHAPES {
        let text = generated(Some(&config(shape)), FIRST)?;
        if shape.is_empty() {
            for (class, found) in [
                (Class::Token, violations(&text)?),
                (Class::Write, write_job_violations(&text)?),
            ] {
                let found = found_jobs("mbx-cluster/ci.yml", &found);
                let (listed, allowed) = listed_and_allowed(class)?;
                let listed: BTreeSet<String> = listed
                    .into_iter()
                    .filter(|key| key.starts_with("mbx-cluster/"))
                    .collect();
                let allowed: BTreeSet<String> = allowed
                    .into_iter()
                    .filter(|key| key.starts_with("mbx-cluster/"))
                    .collect();
                exception_verdict(&found, &listed, &allowed)
                    .map_err(|error| format!("{error}: {shape}"))?;
            }
        }
        let jobs = document(&text)?["jobs"].clone();
        let holders = ids(&jobs, |job| job["permissions"]["id-token"] == "write");
        assert_eq!(holders, BTreeSet::from([GRANT.to_owned()]), "{shape}");
        assert_eq!(count(&text, &["id-token"]), 1, "{shape}");
    }
    Ok(())
}

#[test]
fn the_grant_job_is_hosted_has_no_checkout_and_runs_only_the_setup_and_the_grant() -> TestResult {
    for shape in SHAPES {
        let jobs = jobs(Some(&config(shape)))?;
        let grant = &jobs[GRANT];
        assert_eq!(grant["runs-on"], "ubuntu-26.04", "{shape}");
        assert_eq!(
            grant["permissions"],
            serde_json::json!({"id-token": "write"})
        );
        assert!(grant["needs"].is_null(), "{shape}");
        assert_eq!(
            grant["outputs"],
            serde_json::json!({"ticket": "${{ steps.grant.outputs.ticket }}"})
        );
        assert!(grant["timeout-minutes"].as_u64().is_some_and(|m| m <= 5));
        assert_eq!(
            steps(grant)
                .iter()
                .map(|step| step["name"].as_str().unwrap_or_default())
                .collect::<Vec<_>>(),
            [
                "Resolve released helper tools",
                "Install velnor-ci 0.1.135",
                LAUNCHER,
                "Request the mbx cache ticket",
            ],
            "{shape}"
        );
        for step in steps(grant) {
            assert_eq!(step["continue-on-error"], true, "{shape}: {step}");
            let setup = step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("tailrocks/velnor-new/actions/setup-velnor@"));
            let launcher = step["run"]
                .as_str()
                .is_some_and(|run| run.starts_with("eval \"$VELNOR_HELPER_INSTALL_"));
            let granting = step["id"] == "grant"
                && step["continue-on-error"] == true
                && step["run"]
                    .as_str()
                    .is_some_and(|run| run.ends_with(" mbx-grant --audience mbx-cache"));
            assert!(setup || launcher || granting, "{shape}: {step}");
        }
        assert!(steps(grant).iter().any(|step| step["id"] == "grant"));
        let text = grant.to_string();
        assert_eq!(
            count(&text, &["checkout", "add-mask", "secrets.", "github.token"]),
            0,
            "{shape}: {text}"
        );
    }
    Ok(())
}

#[test]
fn a_job_redeems_exactly_when_it_needs_the_grant_and_the_verdict_waits_for_it() -> TestResult {
    for shape in SHAPES {
        let jobs = jobs(Some(&config(shape)))?;
        let redeemers = ids(&jobs, |job| redeem_step(job).is_some());
        let waiters = ids(&jobs, needs_grant);
        let expected: BTreeSet<String> = if shape.is_empty() {
            ["rust"].map(str::to_owned).into()
        } else {
            ["rust-lint", "rust-test"].map(str::to_owned).into()
        };
        assert_eq!(redeemers, expected, "{shape}");
        assert_eq!(
            waiters,
            expected
                .iter()
                .cloned()
                .chain([String::from("required")])
                .collect(),
            "{shape}"
        );
        assert!(jobs[GRANT].is_object(), "{shape}");
    }
    Ok(())
}

#[test]
fn nothing_that_compiles_means_no_grant_job() -> TestResult {
    let mut repo = view(&[], Some(ON))?;
    pin_helper(&mut repo, FIRST)?;
    let text = workflow(&repo)?;
    assert!(!text.contains(GRANT) && !text.contains(REDEEM), "{text}");
    Ok(())
}

#[test]
fn the_redeem_step_follows_the_helper_install_and_carries_only_the_ticket() -> TestResult {
    for shape in SHAPES {
        let jobs = jobs(Some(&config(shape)))?;
        for (id, job) in jobs.as_object().ok_or("no jobs")? {
            let Some(at) = steps(job).iter().position(|step| step["name"] == REDEEM) else {
                continue;
            };
            let launcher = steps(job)
                .iter()
                .position(|step| step["name"] == LAUNCHER)
                .ok_or("no launcher step")?;
            assert!(at > launcher, "{shape} {id}");
            for before in &steps(job)[..at] {
                let name = before["name"].as_str().unwrap_or_default();
                assert!(
                    [
                        "Check out",
                        "Resolve released helper tools",
                        LAUNCHER,
                        "Private mbx store",
                        "Keep mbx build-script outputs in target",
                    ]
                    .contains(&name)
                        || name.starts_with("Install velnor-ci")
                        || before["id"] == "plan",
                    "{shape} {id}: {name} runs before the redeem"
                );
            }
            let step = &steps(job)[at];
            assert_eq!(
                step["env"],
                serde_json::json!({"MBX_TICKET": "${{ needs.mbx-grant.outputs.ticket }}"})
            );
            assert_eq!(step["continue-on-error"], true);
            assert!(step["with"].is_null() && step["id"].is_null());
        }
    }
    Ok(())
}

#[test]
fn no_github_token_or_secret_reaches_any_step_the_key_adds() -> TestResult {
    let markers = [
        "github.token",
        "secrets.",
        "GITHUB_TOKEN",
        "MBX_RUN_PROOF",
        "run_proof",
    ];
    for shape in SHAPES {
        let off = generated(Some(shape.as_bytes()), FIRST)?;
        let on = generated(Some(&config(shape)), FIRST)?;
        assert_eq!(count(&on, &markers), count(&off, &markers), "{shape}");
    }
    Ok(())
}

#[test]
fn the_redeem_runs_on_a_self_hosted_runner_with_a_ticket_and_the_grant_on_trusted_events()
-> TestResult {
    let jobs = jobs(Some(&config("shape = 'groups'\n")))?;
    let redeem = redeem_step(&jobs["rust-lint"]).ok_or("no redeem")?["if"]
        .as_str()
        .ok_or("no redeem condition")?
        .to_owned();
    for (runner, ticket, expected) in [
        ("self-hosted", "eyJ.eyJ.sig", true),
        ("self-hosted", "", false),
        ("github-hosted", "eyJ.eyJ.sig", false),
        ("github-hosted", "", false),
    ] {
        let got = evaluate(&redeem, &context(runner, ticket, "push", ""))?;
        assert_eq!(got.truthy(), expected, "{runner} ticket={ticket}");
    }
    let grant = steps(&jobs[GRANT])
        .iter()
        .find(|step| step["id"] == "grant")
        .and_then(|step| step["if"].as_str())
        .ok_or("no grant condition")?
        .to_owned();
    for (event, head, expected) in [
        ("push", "", true),
        ("merge_group", "", true),
        ("schedule", "", true),
        ("workflow_dispatch", "", true),
        ("pull_request", "owner/repo", true),
        ("pull_request", "fork/repo", false),
        ("pull_request_target", "owner/repo", false),
        ("issue_comment", "owner/repo", false),
        ("workflow_run", "", false),
    ] {
        let got = evaluate(&grant, &context("github-hosted", "", event, head))?;
        assert_eq!(got.truthy(), expected, "{event} head={head}");
    }
    for shape in SHAPES {
        let tree = document(&generated(
            Some(&config(&format!("pr_ci = 'label'\n{shape}"))),
            FIRST,
        )?)?;
        let results = simulate(&tree, &pull(false, &[]), &[])?;
        let consumer = if shape.is_empty() {
            "rust"
        } else {
            "rust-lint"
        };
        for id in [GRANT, consumer] {
            assert_eq!(state(&results, id), "success", "{shape} {id}");
        }
    }
    Ok(())
}

#[test]
fn the_workflow_decides_no_mode_and_names_no_branch() -> TestResult {
    for shape in SHAPES {
        let off = generated(Some(shape.as_bytes()), FIRST)?;
        let on = generated(Some(&config(shape)), FIRST)?;
        let needles = [
            "default_branch",
            "read-write",
            "read-only",
            "MBX_MODE",
            "MBX_REMOTE",
        ];
        assert_eq!(count(&on, &needles), count(&off, &needles), "{shape}");
        let jobs = document(&on)?["jobs"].clone();
        for step in jobs
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, job)| redeem_step(job))
        {
            assert_eq!(step["env"].as_object().map(serde_json::Map::len), Some(1));
        }
    }
    Ok(())
}

#[test]
fn a_helper_older_than_the_value_refuses_it_and_still_accepts_the_other_value() {
    let error = generated(Some(ON), "0.1.128").expect_err("an old helper and cluster");
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::ConfigKeyHelperTooOld {
                key: "cache.mbx_remote",
                value: Some("cluster"),
                first: (0, 1, 135),
                ..
            })
        ),
        "{error:?}"
    );
    assert!(generated(Some(ON), FIRST).is_ok());
    let other = b"[cache]\nmbx_remote = \"github-actions\"\n";
    assert!(generated(Some(other), "0.1.128").is_ok());
}

#[test]
fn cluster_conflicts_with_mbx_off_and_each_is_accepted_alone() {
    let both = b"[cache]\nmbx_remote = \"cluster\"\nmbx = false\n";
    let error = generated(Some(both), FIRST).expect_err("cluster with mbx off");
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::Detect(DetectError::Invalid {
                reason: Reason::MbxOffConflict("cache.mbx_remote"),
                ..
            }))
        ),
        "{error:?}"
    );
    assert!(generated(Some(b"[cache]\nmbx = false\n"), FIRST).is_ok());
    assert!(generated(Some(ON), FIRST).is_ok());
}

#[test]
fn a_private_dependency_refuses_cluster_as_it_refuses_github_actions() -> TestResult {
    for (config, helper) in [
        (ON, FIRST),
        (
            b"[cache]\nmbx_remote = \"github-actions\"\n".as_slice(),
            "0.1.88",
        ),
    ] {
        let mut repo = view(&["Cargo.toml"], Some(config))?;
        pin_helper(&mut repo, helper)?;
        repo.files
            .insert(RepoPath::new("Cargo.lock")?, GIT_LOCK.to_vec());
        let text = workflow(&repo)
            .expect_err("private sources and the remote cache")
            .to_string();
        assert!(
            text.contains("cache.mbx_remote") && text.contains("shared-lib"),
            "{text}"
        );
    }
    Ok(())
}
