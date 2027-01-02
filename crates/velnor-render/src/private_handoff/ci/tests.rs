use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::Duration;

use velnor_model::{
    BuildRecord, CommitSha, Concurrency, HelperRelease, HelperVersion, HostedRunners, Job, JobId,
    LaneFeatures, LintSyntax, MbxStats, Permissions, Platform, PrRun, PrivateProducer,
    PrivateSources, ReleaseAsset, Routing, RunnerLabel, Sha256, Step, StepKind, Triggers,
    TrustedRunners, When, WorkflowPlan,
};

use crate::{Rule, RuleViolation, render, rendered_workflow};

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
        concurrency: Concurrency {
            pull_requests: velnor_model::PullRequestCancel::OlderRuns,
            push: velnor_model::CancelSupersededPush::Off,
        },
        permissions: Permissions::default(),
        fork_runner: RunnerLabel::from_static("ubuntu-26.04"),
        hosted_runners: HostedRunners::default(),
        trusted_runners: TrustedRunners::default(),
        routing: Routing::default(),
        mbx_linker: None,
        mbx_prefetch: false,
        mbx_scheduler: false,
        bun_env: Vec::new(),
        bun_test_parallel: Some(4),
        jobs,
    }
}

#[test]
fn rendered_diamond_preserves_recipient_budgets_and_producer_timeout() {
    let jobs = vec![
        job("shared", &[], 3),
        job("left", &["shared"], 5),
        job("right", &["shared"], 7),
        job("join", &["left", "right"], 11),
    ];
    let plan = workflow_with_producer(jobs);
    let (producer_timeout, recipients) = rendered_producer_budgets(&plan);

    assert_eq!(producer_timeout, 36);
    assert_recipient_budget(&recipients, "shared", 3);
    assert_recipient_budget(&recipients, "left", 8);
    assert_recipient_budget(&recipients, "right", 10);
    assert_recipient_budget(&recipients, "join", 21);
}

#[test]
fn rendered_forty_job_chain_includes_all_recipient_budgets() {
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
    let plan = workflow_with_producer(jobs);
    let (producer_timeout, recipients) = rendered_producer_budgets(&plan);

    assert_eq!(producer_timeout, 95);
    for index in 0_u16..40 {
        assert_recipient_budget(&recipients, &format!("job_{index}"), 2 * (40 - index));
    }
}

#[test]
fn rendered_shared_subgraphs_reuse_queue_budgets() {
    let layers: u16 = 30;
    let mut jobs = Vec::with_capacity(usize::from(layers) * 2);
    for layer in 0..layers {
        for side in 0..2 {
            let id = format!("layer_{layer}_{side}");
            let mut current = job(&id, &[], 1);
            if layer + 1 < layers {
                current.needs = (0..2)
                    .map(|next| {
                        JobId::new(format!("layer_{}_{next}", layer + 1))
                            .expect("valid test job id")
                    })
                    .collect();
            }
            jobs.push(current);
        }
    }
    let plan = workflow_with_producer(jobs);
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(rendered_producer_budgets(&plan));
    });

    let (producer_timeout, recipients) = receive
        .recv_timeout(Duration::from_secs(5))
        .expect("public rendering must memoise shared queue budgets");
    assert_eq!(producer_timeout, 45);
    assert_recipient_budget(&recipients, "layer_0_0", 30);
}

fn rendered_asset_producer(version: &str) -> String {
    let helper = HelperRelease::new(
        HelperVersion::new(version).expect("valid helper version"),
        CommitSha::new("a".repeat(40)).expect("valid helper commit"),
        BTreeMap::from([(
            Platform::LinuxX64,
            Sha256::new("b".repeat(64)).expect("valid helper digest"),
        )]),
    )
    .expect("valid helper release");
    let mut recipient = job("recipient", &[], 1);
    recipient.steps.push(Step {
        kind: StepKind::InstallHelper(helper),
        directory: None,
        manifest: None,
        features: LaneFeatures::default(),
        target_dir: None,
        when: When::Success,
        skip_after_merge_group: None,
        reuse: None,
        skip_when_cold: false,
        private_repo: false,
        pr: PrRun::Always,
        gate: None,
        any_gate: Vec::new(),
        reads: None,
        hosted_only: false,
        setup_order: velnor_model::SetupOrder::Unordered,
        timeout_minutes: None,
    });
    let mut plan = workflow_with_producer(vec![recipient]);
    plan.jobs
        .iter_mut()
        .find(|job| job.id.as_str() == "private-sources")
        .and_then(|job| job.producer.as_mut())
        .expect("producer exists")
        .assets
        .push(ReleaseAsset {
            owner: "acme".to_owned(),
            repo: "private".to_owned(),
            tag: "v1".to_owned(),
            name: "archive.tar".to_owned(),
            sha256: "a".repeat(64),
            dest: "target".to_owned(),
        });

    render(&plan, LintSyntax::Jactionlint)
        .expect("workflow renders")
        .into_values()
        .collect()
}

#[test]
fn rendered_producer_asset_recheck_fails_when_visibility_is_unavailable() {
    let yaml = rendered_asset_producer("0.1.135");

    assert!(yaml.contains("private_asset_producer_recheck_0"), "{yaml}");
    assert!(
        yaml.contains("velnor-ci cache private-recheck --fail-unavailable"),
        "{yaml}"
    );
    assert!(
        yaml.contains("steps.private_asset_producer_recheck_0.outputs.not_public == ''true''"),
        "{yaml}"
    );
}

fn workflow_with_producer(mut jobs: Vec<Job>) -> WorkflowPlan {
    let recipients = jobs.iter().map(|job| job.id.clone()).collect();
    let mut producer = job("private-sources", &[], 1);
    producer.producer = Some(PrivateProducer {
        sources: PrivateSources {
            app_id: "app".to_owned(),
            private_key: "key".to_owned(),
            environment: Some("private".to_owned()),
            signing_public_key: Some("public".to_owned()),
            owner: "acme".to_owned(),
            repositories: vec!["private".to_owned()],
            runner: None,
            hold: None,
        },
        recipients,
        assets: Vec::new(),
    });
    jobs.push(producer);
    workflow(jobs)
}

fn rendered_producer_budgets(plan: &WorkflowPlan) -> (u16, String) {
    let rendered = rendered_workflow(plan).expect("workflow renders");
    let producer = rendered
        .jobs
        .iter()
        .find(|job| job.id == "private-sources")
        .expect("rendered producer job exists");
    let recipients = producer
        .steps
        .iter()
        .flat_map(|step| &step.env)
        .find(|(name, _)| name == "VELNOR_SOURCES_RECIPIENTS")
        .map(|(_, value)| value.clone())
        .expect("producer renders recipient budgets");
    let crate::rules::Value::Expr(recipients) = recipients else {
        panic!("recipient budgets render as an expression")
    };
    (producer.timeout_minutes, recipients)
}

fn assert_recipient_budget(recipients: &str, id: &str, timeout: u16) {
    assert!(
        recipients.contains(&format!(
            "\"job_key\":\"{id}\",\"job_name\":\"{id}\",\"timeout_minutes\":{timeout}"
        )),
        "recipient {id} must have timeout budget {timeout}: {recipients}"
    );
}

#[test]
fn rendered_workflow_reports_needs_cycles_as_rule_violations() {
    let plan = workflow(vec![
        job("first", &["second"], 3),
        job("second", &["first"], 5),
    ]);

    let violations = render(&plan, LintSyntax::Jactionlint).expect_err("needs cycle is invalid");

    assert_eq!(
        violations,
        vec![RuleViolation {
            job: "first".to_owned(),
            step: 0,
            rule: Rule::NeedsCycle("first".to_owned()),
        }]
    );
}

#[test]
fn rendered_producer_saves_no_asset_and_rechecks_nothing_below_the_recheck_floor() {
    let yaml = rendered_asset_producer("0.1.128");

    assert!(yaml.contains("release-asset-0"), "{yaml}");
    assert!(!yaml.contains("Save the verified release asset"), "{yaml}");
    assert!(!yaml.contains("private-recheck"), "{yaml}");
}
