// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_with_notes};
use velnor_model::{
    BaseScope, SourcesRegistry, BuildRecord, CacheKey, CacheRoot, Concurrency, Host, Job, JobId, LaneFeatures,
    LintSyntax, Permissions, PrRun, PullRequestType, RepoPath, RepoView, RootSlug, RunnerLabel, SetupOrder,
    Step, StepKind, Triggers, WORKFLOW_PATH, When, WorkflowPlan,
};
use velnor_render::render;

use crate::archive::jobs_of;
use crate::base_save::{names, step};
use crate::facts::TestResult;
use crate::pipeline::{view, workflow};

const FETCH_STEP: &str = "Fetch the sources of every root";
const SAVE_STEP: &str = "Save the sources cache";

pub(crate) fn repo(
    manifests: &[&str],
    helper: &str,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut repo = view(manifests, None)?;
    let lock = RepoPath::new(".velnor/rust-ci.lock")?;
    let text = String::from_utf8(repo.files.remove(&lock).ok_or("no helper lock")?)?;
    repo.files
        .insert(lock, text.replace("0.1.81", helper).into_bytes());
    Ok(repo)
}

fn many(count: usize) -> Vec<String> {
    (0..count)
        .map(|index| {
            if index == 0 {
                "Cargo.toml".to_owned()
            } else {
                format!("services/payments-gateway-region-{index:02}/Cargo.toml")
            }
        })
        .collect()
}

fn savers(text: &str) -> Vec<(String, String)> {
    jobs_of(text)
        .into_iter()
        .filter(|(_, block)| step(block, SAVE_STEP).is_some())
        .collect()
}

#[test]
fn a_helper_with_sources_fetch_gets_one_step_listing_every_root_in_order() -> TestResult {
    let text = workflow(&repo(
        &["Cargo.toml", "xtask/Cargo.toml", "tools/Cargo.toml"],
        "0.1.88",
    )?)?;
    let savers = savers(&text);
    assert!(savers.len() >= 3, "{}", savers.len());
    for (id, block) in savers {
        let all = names(&block);
        let fetches: Vec<&String> = all
            .iter()
            .filter(|name| name.starts_with("Fetch the sources of "))
            .collect();
        assert_eq!(fetches, [FETCH_STEP], "{id}");
        let fetch = step(&block, FETCH_STEP).ok_or("no fetch")?;
        assert!(
            fetch
                .lines()
                .any(|line| line.trim() == "run: velnor-ci sources fetch --roots . ./tools ./xtask"),
            "{id}: {fetch}"
        );
        assert!(!fetch.contains("working-directory"), "{fetch}");
        assert!(fetch.contains("continue-on-error: true"), "{fetch}");
        assert!(
            fetch.contains("steps.base.outputs.sources == ''true''"),
            "{fetch}"
        );
        assert!(fetch.contains("cache-hit != ''true''"), "{fetch}");
        let position = |wanted: &str| all.iter().position(|name| name == wanted);
        assert!(position(FETCH_STEP) < position(SAVE_STEP), "{id}");
    }
    Ok(())
}

#[test]
fn the_sources_save_still_requires_the_one_fetch_to_succeed() -> TestResult {
    let text = workflow(&repo(&["Cargo.toml", "xtask/Cargo.toml"], "0.1.88")?)?;
    let savers = savers(&text);
    assert!(savers.len() >= 2, "{}", savers.len());
    for (id, block) in savers {
        let save = step(&block, SAVE_STEP).ok_or("no save")?;
        assert!(
            save.contains("steps.sources_fetch_all.outcome == ''success''"),
            "{id}: {save}"
        );
        let fetch = step(&block, FETCH_STEP).ok_or("no fetch")?;
        assert!(fetch.contains("id: sources_fetch_all"), "{id}: {fetch}");
    }
    Ok(())
}

#[test]
fn a_helper_without_sources_fetch_keeps_one_step_per_root_and_the_sixteen_root_refusal()
-> TestResult {
    let text = workflow(&repo(&["Cargo.toml", "xtask/Cargo.toml"], "0.1.81")?)?;
    for (id, block) in savers(&text) {
        assert!(step(&block, FETCH_STEP).is_none(), "{id}");
        for position in 0..2 {
            let fetch = step(&block, &format!("Fetch the sources of root {position}"))
                .ok_or("no per-root fetch")?;
            assert!(
                fetch.contains("velnor-ci run -- cargo fetch --locked"),
                "{id}: {fetch}"
            );
        }
    }
    let manifests = many(17);
    let names: Vec<&str> = manifests.iter().map(String::as_str).collect();
    match expected_with_notes(&repo(&names, "0.1.81")?) {
        Err(GenerateError::TooManySourceRoots(17)) => Ok(()),
        other => Err(format!("17 roots with 0.1.81: {:?}", other.map(|_| ())).into()),
    }
}

#[test]
fn the_released_helpers_without_sources_fetch_keep_the_per_root_steps_and_the_limit() -> TestResult
{
    for helper in ["0.1.82", "0.1.83", "0.1.84", "0.1.85", "0.1.86", "0.1.87"] {
        let text = workflow(&repo(&["Cargo.toml", "xtask/Cargo.toml"], helper)?)?;
        for (id, block) in savers(&text) {
            assert!(step(&block, FETCH_STEP).is_none(), "{helper} {id}");
            assert!(
                step(&block, "Fetch the sources of root 1").is_some(),
                "{helper} {id}"
            );
        }
        let manifests = many(17);
        let names: Vec<&str> = manifests.iter().map(String::as_str).collect();
        match expected_with_notes(&repo(&names, helper)?) {
            Err(GenerateError::TooManySourceRoots(17)) => {}
            other => return Err(format!("{helper}: {:?}", other.map(|_| ())).into()),
        }
    }
    Ok(())
}

#[test]
fn twenty_roots_fit_the_workflow_limit_with_the_single_fetch_step() -> TestResult {
    let manifests = many(20);
    let names: Vec<&str> = manifests.iter().map(String::as_str).collect();
    let text = workflow(&repo(&names, "0.1.88")?)?;
    assert!(text.len() <= 494_000, "{} bytes", text.len());
    let savers = savers(&text);
    assert!(savers.len() >= 20, "{}", savers.len());
    let lists: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("VELNOR_SOURCE_ROOTS_"))
        .collect();
    let [list] = lists[..] else {
        return Err(format!("one workflow env entry per root list: {lists:?}").into());
    };
    let (name, value) = list.split_once(": ").ok_or("no value")?;
    assert_eq!(
        value.trim_matches('\'').split_whitespace().count(),
        20,
        "one word per root: {value}"
    );
    for (id, block) in &savers {
        let fetch = step(block, FETCH_STEP).ok_or("no fetch")?;
        let run = fetch
            .lines()
            .find_map(|line| line.trim().strip_prefix("run: "))
            .ok_or("no run")?;
        assert!(
            run.ends_with(&format!("--roots $VELNOR_SOURCE_ROOTS_{name}")),
            "{id}: {run}"
        );
    }
    Ok(())
}

fn long_roots(count: usize) -> Result<Vec<RepoPath>, Box<dyn std::error::Error>> {
    (0..count)
        .map(|index| {
            Ok(RepoPath::new(format!(
                "r{index:02}/{}/Cargo.toml",
                "x".repeat(96)
            ))?)
        })
        .collect()
}

fn step_of(kind: StepKind) -> Step {
    Step {
        kind,
        directory: None,
        manifest: None,
        features: LaneFeatures::default(),
        target_dir: None,
        when: When::Success,
        pr: PrRun::Always,
        gate: None,
        reads: None,
        setup_order: SetupOrder::Unordered,
        timeout_minutes: None,
        skip_after_merge_group: None,
        reuse: None,
        skip_when_cold: false,
        private_repo: false,
        hosted_only: false,
        any_gate: Vec::new(),
    }
}

fn render_fetch(manifests: Vec<RepoPath>) -> Result<String, Box<dyn std::error::Error>> {
    let lane = RootSlug::new("rust")?;
    let root = CacheRoot::new(&RepoPath::new("Cargo.toml")?, RepoPath::new("target")?);
    let plan = WorkflowPlan {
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
        fork_runner: RunnerLabel::new("ubuntu-26.04")?,
        hosted_runners: velnor_model::HostedRunners::new(vec![RunnerLabel::new("ubuntu-26.04")?]),
        trusted_runners: velnor_model::TrustedRunners::default(),
        routing: velnor_model::Routing::default(),
        mbx_linker: None,
        mbx_prefetch: false,
        mbx_scheduler: false,
        bun_env: Vec::new(),
        bun_test_parallel: Some(4),
        jobs: vec![Job {
            id: JobId::new("rust")?,
            name: None,
            comment: None,
            needs: Vec::new(),
            when: When::Success,
            pr: PrRun::Always,
            runs_on: RunnerLabel::new("ubuntu-26.04")?,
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
            steps: vec![
                step_of(StepKind::SourcesFetchAll { lane, manifests }),
                step_of(StepKind::CacheSave(CacheKey::Sources {
                    host: Host,
                    lane: root,
                    scope: BaseScope::Shared,
                    registry: SourcesRegistry::Primary,
                })),
            ],
        }],
    };
    let files = render(&plan, LintSyntax::Jactionlint).map_err(|found| format!("{found:?}"))?;
    Ok(files.get(&WORKFLOW_PATH).ok_or("no workflow")?.clone())
}

#[test]
fn roots_that_overflow_one_run_value_are_fetched_by_chained_steps() -> TestResult {
    let text = render_fetch(long_roots(20)?)?;
    let block = jobs_of(&text).into_iter().next().ok_or("no job")?.1;
    let all = names(&block);
    let fetches: Vec<&String> = all
        .iter()
        .filter(|name| name.starts_with(FETCH_STEP))
        .collect();
    assert!(fetches.len() >= 2, "{all:?}");
    let mut roots = 0;
    for (index, name) in fetches.iter().enumerate() {
        let fetch = step(&block, name).ok_or("no fetch")?;
        let run = fetch
            .lines()
            .find_map(|line| line.trim().strip_prefix("run: "))
            .ok_or("no run")?;
        assert!(run.chars().count() <= 2_000, "{} characters", run.len());
        roots += run
            .split_whitespace()
            .filter(|word| word.starts_with("./") || *word == ".")
            .count();
        let id = |at: usize| match at {
            0 => "sources_fetch_all".to_owned(),
            at => format!("sources_fetch_all_{at}"),
        };
        assert!(fetch.contains(&format!("id: {}", id(index))), "{fetch}");
        assert!(fetch.contains("continue-on-error: true"), "{fetch}");
        if let Some(previous) = index.checked_sub(1) {
            assert!(
                fetch.contains(&format!("steps.{}.outcome == ''success''", id(previous))),
                "{fetch}"
            );
        }
    }
    assert_eq!(roots, 20, "every root is fetched exactly once");
    let save = step(&block, SAVE_STEP).ok_or("no save")?;
    assert!(
        save.contains(&format!(
            "steps.sources_fetch_all_{}.outcome == ''success''",
            fetches.len() - 1
        )),
        "{save}"
    );
    Ok(())
}

#[test]
fn roots_that_fit_one_run_value_keep_the_single_step() -> TestResult {
    let text = render_fetch(long_roots(3)?)?;
    let block = jobs_of(&text).into_iter().next().ok_or("no job")?.1;
    let all = names(&block);
    assert_eq!(
        all.iter()
            .filter(|name| name.starts_with(FETCH_STEP))
            .count(),
        1,
        "{all:?}"
    );
    Ok(())
}
