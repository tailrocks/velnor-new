use velnor_model::{
    BuildRecord, Concurrency, HostedRunners, Job, JobId, MbxStats, Permissions, PrRun, Routing,
    RunnerLabel, Triggers, TrustedRunners, When, WorkflowPlan,
};

use crate::{Rule, RuleViolation, render};

use super::QueueBudgets;

fn job(id: &str, needs: &[&str], timeout_minutes: u16) -> Job {
    Job {
        id: JobId::new(id.to_owned()).expect("valid test job id"),
        name: None,
        comment: None,
        needs: needs
            .iter()
            .map(|need| JobId::new((*need).to_owned()).expect("valid test job id"))
            .collect(),
        when: When::Success,
        pr: PrRun::Always,
        runs_on: RunnerLabel::from_static("ubuntu-26.04"),
        permissions: Permissions::default(),
        timeout_minutes,
        gate: None,
        skip_after_merge_group: None,
        reuse: None,
        plan_outputs: Vec::new(),
        group_outputs: Vec::new(),
        reports_ignored: false,
        build_record: BuildRecord::Unrecorded,
        chained_saves: false,
        anchor_key_output: false,
        mbx_stats: MbxStats::default(),
        selection_name: None,
        machine: None,
        producer: None,
        steps: Vec::new(),
    }
}

fn workflow(jobs: Vec<Job>) -> WorkflowPlan {
    WorkflowPlan {
        name: "test".to_owned(),
        triggers: Triggers {
            pull_request: Vec::new(),
            push_branch: None,
            merge_group: false,
            schedule: None,
            workflow_dispatch: false,
        },
        concurrency: Concurrency::CancelOlderPullRequestRuns,
        permissions: Permissions::default(),
        fork_runner: RunnerLabel::from_static("ubuntu-26.04"),
        hosted_runners: HostedRunners::default(),
        trusted_runners: TrustedRunners::default(),
        routing: Routing::default(),
        jobs,
    }
}

#[test]
fn queue_budgets_preserve_diamond_path_maxima() {
    let jobs = vec![
        job("shared", &[], 3),
        job("left", &["shared"], 5),
        job("right", &["shared"], 7),
        job("join", &["left", "right"], 11),
    ];
    let budgets = QueueBudgets::for_jobs(&jobs).expect("acyclic graph has budgets");

    assert_eq!(budgets.get(&jobs[0]), 3);
    assert_eq!(budgets.get(&jobs[1]), 8);
    assert_eq!(budgets.get(&jobs[2]), 10);
    assert_eq!(budgets.get(&jobs[3]), 21);
}

#[test]
fn queue_budgets_include_all_forty_jobs_in_a_chain() {
    let jobs: Vec<_> = (0..40)
        .map(|index| {
            let id = format!("job_{index}");
            if index < 39 {
                let need = format!("job_{}", index + 1);
                job(&id, &[&need], 2)
            } else {
                job(&id, &[], 2)
            }
        })
        .collect();
    let budgets = QueueBudgets::for_jobs(&jobs).expect("acyclic graph has budgets");

    assert_eq!(budgets.get(&jobs[0]), 80);
}

#[test]
fn rendered_workflow_reports_needs_cycles_as_rule_violations() {
    let plan = workflow(vec![
        job("first", &["second"], 3),
        job("second", &["first"], 5),
    ]);

    let violations = render(&plan).expect_err("needs cycle is invalid");

    assert_eq!(
        violations,
        vec![RuleViolation {
            job: "first".to_owned(),
            step: 0,
            rule: Rule::NeedsCycle("first".to_owned()),
        }]
    );
}
