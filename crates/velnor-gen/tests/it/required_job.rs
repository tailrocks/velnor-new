// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use velnor_model::RepoPath;
use velnor_render::MAX_RUN_CHARACTERS;

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::pipeline::{HELPER_LOCK, view, workflow};

fn released(version: &str, roots: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let mut view = view(roots, None)?;
    let lock = String::from_utf8(HELPER_LOCK.to_vec())?.replacen("0.1.81", version, 1);
    view.files
        .insert(RepoPath::new(".velnor/rust-ci.lock")?, lock.into_bytes());
    workflow(&view)
}

fn required(text: &str) -> Result<&str, &'static str> {
    text.find("  required:\n")
        .map(|at| {
            let job = &text[at..];
            let end = job.find("\n  cache:\n").map_or(job.len(), |at| at + 1);
            &job[..end]
        })
        .ok_or("no required job")
}

fn gate_line(text: &str) -> Result<&str, &'static str> {
    required(text)?
        .lines()
        .find_map(|line| line.trim().strip_prefix("GATE_SPEC: '"))
        .map(|line| line.trim_end_matches('\''))
        .ok_or("no gate spec")
}

fn words(line: &str, flag: &str) -> Vec<String> {
    let all: Vec<&str> = line.split(' ').collect();
    all.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].to_owned())
        .collect()
}

#[test]
fn a_helper_that_has_gate_renders_a_verified_gate_without_a_checkout() -> TestResult {
    let text = released("0.1.81", &["Cargo.toml", "lab/Cargo.toml"])?;
    let job = required(&text)?;
    assert!(job.contains(
        "    if: '${{ (github.event_name != ''pull_request'' || (startsWith(github.ref, ''refs/pull/'') && github.event.pull_request.state != ''closed'')) && (always()) }}'\n"
    ));
    assert!(!job.contains("Check out"));
    assert!(!job.contains("Fail when a Rust job failed or was cancelled"));
    assert!(!job.contains("Verify the released helper"));
    assert!(job.contains("      - name: Install velnor-ci 0.1.81\n"));
    assert!(job.contains(
        "        env:\n          NEEDS_JSON: '${{ toJSON(needs) }}'\n          GATE_SPEC: '"
    ));
    assert!(job.contains("\"$VELNOR_EXEC\" gate --spec-env GATE_SPEC'\n"));
    assert_eq!(
        gate_line(&text)?,
        "--plan rust-plan --job rust-plan=always --job rust-root=lane:root --job rust-lab=lane:lab --job rust-inputs-audit=schedule-or-dispatch --tests rust-root=root --tests rust-lab=lab"
    );
    Ok(())
}

#[test]
fn the_required_job_cannot_be_skipped_when_the_run_is_cancelled() -> TestResult {
    let text = released("0.1.81", &["Cargo.toml", "lab/Cargo.toml"])?;
    let job = required(&text)?;
    let condition = job
        .lines()
        .find_map(|line| line.strip_prefix("    if: "))
        .ok_or("no job condition")?;
    assert!(condition.contains("always()"), "{condition}");
    assert!(!condition.contains("cancelled()"), "{condition}");
    assert!(
        job.contains("velnor-ci gate") || job.contains("contains(needs.*.result, ''cancelled'')"),
        "the job must fail when a needed job was cancelled"
    );
    Ok(())
}

#[test]
fn the_plan_job_exports_the_tests_flag_of_every_lane_that_counts_tests() -> TestResult {
    let text = released("0.1.81", &["Cargo.toml", "lab/Cargo.toml"])?;
    for slug in ["root", "lab"] {
        assert!(text.contains(&format!(
            "      rust_{slug}_tests: '${{{{ steps.plan.outputs.rust_{slug}_tests }}}}'\n"
        )));
    }
    Ok(())
}

#[test]
fn one_job_exports_its_own_plan_flag_and_the_gate_reads_it_from_that_job() -> TestResult {
    let text = released("0.1.81", &["Cargo.toml"])?;
    let line = gate_line(&text)?;
    assert_eq!(line, "--plan rust --job rust=always --tests rust=root");
    assert!(text.contains("      rust_root_tests: '${{ steps.plan.outputs.rust_root_tests }}'\n"));
    assert!(text.contains("      tests_run: '${{ steps.test.outputs.tests_run }}'\n"));
    assert!(text.contains("      tests_listed: '${{ steps.test.outputs.tests_listed }}'\n"));
    assert!(text.contains(
        "      # jactionlint ignore=unused-job-output\n      tests_by_package: '${{ steps.test.outputs.tests_by_package }}'\n"
    ));
    Ok(())
}

#[test]
fn the_test_job_exports_the_ignored_count_only_for_a_helper_that_reports_it() -> TestResult {
    let output = "tests_ignored: '${{ steps.test.outputs.tests_ignored }}'\n";
    let older = released("0.1.85", &["Cargo.toml"])?;
    assert!(older.contains("tests_listed: "), "{older}");
    assert!(!older.contains("tests_ignored"), "{older}");
    let newer = released("0.1.86", &["Cargo.toml"])?;
    assert!(newer.contains(output), "{newer}");
    Ok(())
}

#[test]
fn the_gate_names_every_job_the_verdict_job_needs() -> TestResult {
    let text = released(
        "0.1.81",
        &["Cargo.toml", "lab/Cargo.toml", "tools/Cargo.toml"],
    )?;
    let job = required(&text)?;
    let needs: Vec<&str> = job
        .lines()
        .skip_while(|line| *line != "    needs:")
        .skip(1)
        .take_while(|line| line.starts_with("      - "))
        .map(|line| line.trim_start_matches("      - "))
        .collect();
    let line = gate_line(&text)?;
    let named: Vec<String> = words(line, "--job")
        .iter()
        .filter_map(|job| job.split_once('=').map(|(id, _)| id.to_owned()))
        .collect();
    assert_eq!(needs, named);
    Ok(())
}

#[test]
fn the_pull_request_audit_of_a_lane_leaves_the_verdict_of_every_job_unchanged() -> TestResult {
    let roots = ["Cargo.toml", "lab/Cargo.toml"];
    let before = released("0.1.115", &roots)?;
    let after = released("0.1.117", &roots)?;
    assert_eq!(gate_line(&after)?, gate_line(&before)?);
    assert_eq!(
        gate_line(&after)?,
        "--plan rust-plan --job rust-plan=always --job rust-root=lane:root --job rust-lab=lane:lab --tests rust-root=root --tests rust-lab=lab"
    );
    Ok(())
}

fn built_from_source() -> Result<String, Box<dyn std::error::Error>> {
    let view = load(&samples().join("helper-source"))?;
    let mut files = expected_files(&view)?;
    files
        .remove(&RepoPath::new(".github/workflows/ci.yml")?)
        .ok_or_else(|| "no workflow".into())
}

#[test]
fn a_helper_built_from_source_never_runs_the_gate_from_the_pull_request_build() -> TestResult {
    let text = built_from_source()?;
    let job = required(&text)?;
    assert!(job.contains("      - name: Install velnor-ci 0.1.81\n"));
    assert!(job.contains("      - name: velnor-ci gate\n"));
    assert!(!job.contains("Download velnor-ci"));
    assert!(!job.contains("download-artifact"));
    assert!(!job.contains("Make velnor-ci executable"));
    assert!(text.contains(
        "      rust_generator_tests: '${{ steps.plan.outputs.rust_generator_tests }}'\n"
    ));
    Ok(())
}

fn long_named_roots(count: usize) -> Vec<String> {
    (0..count)
        .map(|index| {
            if index == 0 {
                "Cargo.toml".to_owned()
            } else {
                format!("crate-with-a-long-directory-name-{index}/Cargo.toml")
            }
        })
        .collect()
}

#[test]
fn sixteen_roots_keep_the_gate_command_short_and_the_spec_in_env() -> TestResult {
    let manifests = long_named_roots(16);
    let roots: Vec<&str> = manifests.iter().map(String::as_str).collect();
    let text = released("0.1.81", &roots)?;
    let spec = gate_line(&text)?;
    assert!(spec.len() > MAX_RUN_CHARACTERS);
    assert_eq!(spec.matches("--tests ").count(), 16);
    assert!(required(&text)?.contains("\"$VELNOR_EXEC\" gate --spec-env GATE_SPEC'\n"));
    Ok(())
}

#[test]
fn sixteen_roots_without_a_helper_path_stay_within_the_workflow_size_limit() -> TestResult {
    let manifests = long_named_roots(16);
    let roots: Vec<&str> = manifests.iter().map(String::as_str).collect();
    let text = released("0.1.81", &roots)?;
    assert!(text.len() <= 500_000, "{} bytes", text.len());
    Ok(())
}

#[test]
fn a_workflow_too_large_to_mark_each_launcher_step_marks_the_jobs_instead() -> TestResult {
    let manifests = long_named_roots(16);
    let roots: Vec<&str> = manifests.iter().map(String::as_str).collect();
    let text = released("0.1.81", &roots)?;
    assert!(text.len() <= 500_000, "{} bytes", text.len());
    let marks: Vec<&str> = text
        .lines()
        .filter(|line| line.trim() == "# jactionlint ignore=shellcheck")
        .collect();
    assert!(!marks.is_empty(), "{text}");
    assert!(
        marks
            .iter()
            .all(|line| *line == "  # jactionlint ignore=shellcheck"),
        "{marks:?}"
    );
    Ok(())
}

#[test]
fn an_oversized_main_workflow_is_rejected_before_returning_generated_files() -> TestResult {
    let manifests: Vec<String> = (0..60)
        .map(|index| {
            if index == 0 {
                "Cargo.toml".to_owned()
            } else {
                format!("crate-with-a-long-directory-name-{index}/Cargo.toml")
            }
        })
        .collect();
    let roots: Vec<&str> = manifests.iter().map(String::as_str).collect();
    let mut view = view(&roots, None)?;
    let lock = "version = 4\n\n[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"git+https://github.com/example/shared-lib?branch=main#0123456789abcdef\"\n";
    view.files
        .insert(RepoPath::new("Cargo.lock")?, lock.as_bytes().to_vec());
    let result = expected_files(&view);
    let Err(velnor_gen::GenerateError::Rules(violations)) = result else {
        return Err("oversized main workflow was not rejected by YAML rules".into());
    };
    let violation = violations.iter().find(|violation| matches!(violation.rule, velnor_render::Rule::WorkflowTooLarge(bytes) if bytes > 500_000)).ok_or("no workflow size violation")?;
    let message = violation.to_string();
    assert!(message.contains("500000 bytes"));
    assert!(message.contains("reduce the workflow size"));
    assert!(message.contains(".github/workflows/ci.yml"), "{message}");
    assert!(message.contains("60 Cargo roots"), "{message}");
    assert!(
        message.contains(&format!(
            "is {} bytes",
            match violation.rule {
                velnor_render::Rule::WorkflowTooLarge(bytes) => bytes,
                _ => 0,
            }
        )),
        "{message}"
    );
    assert!(message.contains("the largest are"), "{message}");
    Ok(())
}

fn many_members(count: usize) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut view = view(&["Cargo.toml", "lab/Cargo.toml"], None)?;
    let lock = String::from_utf8(HELPER_LOCK.to_vec())?;
    view.files
        .insert(RepoPath::new(".velnor/rust-ci.lock")?, lock.into_bytes());
    let metadata = view
        .rust_metadata
        .get_mut(&RepoPath::new("Cargo.toml")?)
        .ok_or("no metadata")?;
    let member = metadata.members.first().ok_or("no member")?.clone();
    metadata.members = (0..count)
        .map(|index| {
            let mut member = member.clone();
            member.name = velnor_model::PackageName::new(format!(
                "package-with-a-long-but-valid-cargo-name-{index}"
            ))?;
            Ok(member)
        })
        .collect::<Result<_, Box<dyn std::error::Error>>>()?;
    Ok(view)
}

#[test]
fn a_large_plan_cannot_overflow_the_required_jobs_needs_environment() -> TestResult {
    let small = expected_files(&many_members(10)?)?;
    assert!(small.values().any(|text| text.contains("velnor-ci gate")));
    let large = expected_files(&many_members(2_500)?);
    assert!(
        matches!(&large, Err(velnor_gen::GenerateError::Rules(violations))
            if violations.iter().any(|violation|
                violation.job == "required"
                    && matches!(violation.rule, velnor_render::Rule::EnvTooLong(_)))),
        "generation must reject the expanded needs context before a runner starts"
    );
    Ok(())
}

#[test]
fn a_package_map_that_does_not_fit_the_needs_environment_is_rejected() -> TestResult {
    let files = expected_files(&many_members(600)?);
    assert!(
        matches!(&files, Err(velnor_gen::GenerateError::Rules(violations))
            if violations.iter().any(|violation|
                violation.job == "required"
                    && matches!(violation.rule, velnor_render::Rule::EnvTooLong(_)))),
        "the map of every selected package must fit the needs environment"
    );
    Ok(())
}

#[test]
fn an_env_value_over_the_limit_is_a_rule_violation() {
    use velnor_render::{
        MAX_ENV_CHARACTERS, RenderedJob, RenderedStep, RenderedWorkflow, Rule, Value, check_rules,
    };
    let step = |value| RenderedStep {
        name: "step".to_owned(),
        run: Some("echo hi".to_owned()),
        env: vec![("SPEC".to_owned(), value)],
        ..RenderedStep::generated()
    };
    let violations = |value| {
        check_rules(&RenderedWorkflow {
            jobs: vec![RenderedJob {
                id: "required".to_owned(),
                runs_on: "ubuntu-26.04".to_owned(),
                timeout_minutes: 10,
                steps: vec![step(value)],
                ..RenderedJob::default()
            }],
        })
        .err()
        .unwrap_or_default()
        .into_iter()
        .map(|violation| violation.rule)
        .collect::<Vec<Rule>>()
    };
    assert_eq!(
        violations(Value::Text("a".repeat(MAX_ENV_CHARACTERS))),
        Vec::<Rule>::new()
    );
    assert_eq!(
        violations(Value::Text("a".repeat(MAX_ENV_CHARACTERS + 1))),
        vec![Rule::EnvTooLong(MAX_ENV_CHARACTERS + 1)]
    );
    for bytes in [MAX_ENV_CHARACTERS, MAX_ENV_CHARACTERS + 1] {
        assert_eq!(
            violations(Value::BoundedExpr {
                text: "${{ toJSON(needs) }}".to_owned(),
                max_bytes: bytes,
            }),
            if bytes == MAX_ENV_CHARACTERS {
                vec![]
            } else {
                vec![Rule::EnvTooLong(bytes)]
            }
        );
    }
    assert_eq!(
        violations(Value::Text("é".repeat(MAX_ENV_CHARACTERS))),
        vec![Rule::EnvTooLong(2 * MAX_ENV_CHARACTERS)]
    );
}
