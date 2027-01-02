// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;

use clap::Parser;
use velnor_ci::cli::{Cli, Command as CiCommand, SourcesCommand};
use velnor_model::{
    BuildRecord, Concurrency, Job, JobId, LaneFeatures, LintSyntax, Permissions, PrRun,
    PullRequestType, RepoPath, RootSlug, RunnerLabel, SetupOrder, Step, StepKind, Triggers,
    WORKFLOW_PATH, When, WorkflowPlan,
};
use velnor_render::render;

pub(crate) fn plan(
    manifests: &[&str],
    runs_on: &str,
    hosted: &[&str],
    trusted_runners: velnor_model::TrustedRunners,
) -> WorkflowPlan {
    let manifests = manifests
        .iter()
        .map(|manifest| RepoPath::new(*manifest).unwrap_or_else(|e| unreachable!("{e}")))
        .collect();
    WorkflowPlan {
        name: "Rust CI".to_owned(),
        triggers: Triggers {
            pull_request: vec![PullRequestType::Opened],
            push_branch: None,
            merge_group: false,
            schedule: None,
            workflow_dispatch: false,
        },
        concurrency: Concurrency {
            pull_requests: velnor_model::PullRequestCancel::OlderRuns,
            push: velnor_model::CancelSupersededPush::Off,
        },
        permissions: Permissions::default(),
        fork_runner: RunnerLabel::new("ubuntu-26.04").unwrap_or_else(|e| unreachable!("{e}")),
        hosted_runners: velnor_model::HostedRunners::new(
            hosted
                .iter()
                .map(|label| RunnerLabel::new(*label).unwrap_or_else(|e| unreachable!("{e}")))
                .collect(),
        ),
        trusted_runners,
        routing: velnor_model::Routing::default(),
        mbx_linker: None,
        mbx_prefetch: false,
        mbx_scheduler: false,
        bun_env: Vec::new(),
        bun_test_parallel: Some(4),
        jobs: vec![Job {
            id: JobId::new("rust").unwrap_or_else(|e| unreachable!("{e}")),
            name: None,
            comment: None,
            needs: Vec::new(),
            when: When::Success,
            pr: PrRun::Always,
            runs_on: RunnerLabel::new(runs_on).unwrap_or_else(|e| unreachable!("{e}")),
            permissions: Permissions::default(),
            timeout_minutes: 10,
            reports_ignored: false,
            anchor_key_output: false,
            build_record: BuildRecord::Unrecorded,
            chained_saves: false,
            mbx_stats: velnor_model::MbxStats::Summary,
            selection_name: None,
            machine: None,
            producer: None,
            gate: None,
            skip_after_merge_group: None,
            reuse: None,
            plan_outputs: Vec::new(),
            group_outputs: Vec::new(),
            steps: vec![Step {
                kind: StepKind::SourcesFetchAll {
                    lane: RootSlug::new("root").unwrap_or_else(|e| unreachable!("{e}")),
                    manifests,
                },
                directory: None,
                manifest: None,
                features: LaneFeatures::default(),
                target_dir: None,
                when: When::FetchSources,
                pr: PrRun::Always,
                skip_after_merge_group: None,
                reuse: None,
                skip_when_cold: false,
                private_repo: false,
                hosted_only: false,
                any_gate: Vec::new(),
                gate: None,
                reads: None,
                setup_order: SetupOrder::Unordered,
                timeout_minutes: None,
            }],
        }],
    }
}

fn rendered_run(manifests: &[&str]) -> String {
    let plan = plan(
        manifests,
        "ubuntu-26.04",
        &["ubuntu-26.04"],
        velnor_model::TrustedRunners::default(),
    );
    let files = render(&plan, LintSyntax::Jactionlint).unwrap_or_else(|e| unreachable!("{e:?}"));
    let text = files
        .get(&WORKFLOW_PATH)
        .unwrap_or_else(|| unreachable!("no workflow"));
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("run: "))
        .unwrap_or_else(|| unreachable!("no run line in {text}"));
    match line
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
    {
        Some(quoted) => quoted.replace("''", "'"),
        None => line.to_owned(),
    }
}

fn argv_of(command: &str) -> Vec<String> {
    let words = command
        .strip_prefix("velnor-ci ")
        .unwrap_or_else(|| unreachable!("{command}"));
    let output = Command::new("sh")
        .arg("-c")
        .arg(format!("printf '%s\\0' {words}"))
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|word| !word.is_empty())
        .map(|word| String::from_utf8_lossy(word).into_owned())
        .collect()
}

fn parsed_roots(manifests: &[&str]) -> Vec<PathBuf> {
    let run = rendered_run(manifests);
    let words = argv_of(&run);
    let cli = Cli::try_parse_from(std::iter::once("velnor-ci".to_owned()).chain(words))
        .unwrap_or_else(|e| unreachable!("the helper rejects {run}: {e}"));
    match cli.command {
        CiCommand::Sources(SourcesCommand::Fetch(args)) => args.roots,
        other => unreachable!("{run} parsed as {other:?}"),
    }
}

#[test]
fn the_generated_fetch_step_is_a_command_the_helper_parses_with_every_root_in_order() {
    assert_eq!(
        parsed_roots(&["Cargo.toml", "xtask/Cargo.toml", "a/b/Cargo.toml"]),
        [".", "./xtask", "./a/b"].map(PathBuf::from)
    );
}

#[test]
fn roots_with_spaces_quotes_or_a_leading_dash_stay_one_argument_each() {
    assert_eq!(
        parsed_roots(&[
            "-odd/Cargo.toml",
            "my root/Cargo.toml",
            "it's/Cargo.toml",
            "$HOME/x/Cargo.toml",
        ]),
        ["./-odd", "./my root", "./it's", "./$HOME/x"].map(PathBuf::from)
    );
}
