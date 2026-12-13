// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use velnor_ci::tools_verify::Verb;
use velnor_ci::tools_verify_step::{Context, run};

use super::tools_verify::{Job, context, discarded, job, rustc};

fn outputs_after(job: &Job, verb: Verb, context: &Context) -> String {
    let _ = fs::remove_file(job.root.join("github_output"));
    run(verb, context).unwrap_or_else(|e| unreachable!("{e}"));
    fs::read_to_string(job.root.join("github_output")).unwrap_or_default()
}

#[test]
fn the_step_writes_the_outputs_that_gate_every_save() {
    let job = job("tools-verify-outputs");
    let first = outputs_after(&job, Verb::Record, &context(&job, "", "push"));
    let anchor = recorded_digest(&first);
    assert_eq!(
        first,
        format!("matches=true\nrecorded=true\ndigest={anchor}\n")
    );
    let mut verified = context(&job, &anchor, "push");
    verified.verified = true;
    assert_eq!(
        outputs_after(&job, Verb::Record, &verified),
        format!("matches=true\nrecorded=false\ndigest={anchor}\n")
    );
    assert_eq!(
        outputs_after(&job, Verb::Check, &context(&job, &anchor, "pull_request")),
        "verified=true\n"
    );
    let mut matched = context(&job, "", "pull_request");
    matched.anchor_matched = true;
    assert_eq!(
        outputs_after(&job, Verb::Read, &matched),
        format!("anchor={anchor}\n")
    );
    fs::write(rustc(&job), "evil binary!").unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        outputs_after(&job, Verb::Record, &verified),
        "matches=false\nrecorded=false\n"
    );
    assert_eq!(
        outputs_after(&job, Verb::Check, &context(&job, &anchor, "push")),
        "verified=false\n"
    );
    assert!(discarded(&job));
    assert_eq!(
        outputs_after(&job, Verb::Check, &context(&job, &anchor, "push")),
        "verified=false\n"
    );
}

pub(crate) fn recorded_digest(outputs: &str) -> String {
    outputs
        .lines()
        .find_map(|line| line.strip_prefix("digest="))
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn record_refuses_an_untrusted_event_and_writes_no_anchor() {
    for (event, git_ref) in [
        ("pull_request", "refs/heads/main"),
        ("merge_group", "refs/heads/main"),
        ("workflow_run", "refs/heads/main"),
        ("push", "refs/heads/feature"),
        ("push", "refs/pull/7/merge"),
    ] {
        let job = job("tools-verify-untrusted-record");
        let mut context = context(&job, "", event);
        context.git_ref = git_ref.to_owned();
        assert_eq!(
            outputs_after(&job, Verb::Record, &context),
            "matches=false\nrecorded=false\n",
            "{event} {git_ref}"
        );
        assert!(fs::symlink_metadata(&job.anchor).is_err(), "{event}");
    }
}

pub(crate) fn step_output(job: &Job, verb: &str, vars: &[(&str, &str)]) -> String {
    let output = job.root.join("github-output");
    let event = job.root.join("event.json");
    fs::write(&event, r#"{"repository":{"default_branch":"main"}}"#).unwrap_or_default();
    let _ = fs::remove_file(&output);
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .env_clear()
        .args(["tools-verify", verb])
        .env("HOME", &job.home)
        .env("RUNNER_TEMP", &job.root)
        .env("GITHUB_OUTPUT", &output)
        .env("GITHUB_EVENT_NAME", "push")
        .env("GITHUB_EVENT_PATH", &event)
        .env("GITHUB_REF", "refs/heads/main")
        .env("GITHUB_REF_PROTECTED", "true")
        .envs(vars.iter().copied());
    let run = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    assert!(run.status.success(), "{run:?}");
    fs::read_to_string(output).unwrap_or_default()
}

#[test]
fn only_the_exact_anchor_digest_lets_the_restored_tools_stay() {
    let job = job("tools-verify-env-probe");
    let anchor = recorded_digest(&step_output(&job, "record", &[]));
    assert_eq!(anchor.len(), 64);
    let cases: [(&str, &str, bool); 4] = [
        ("unset", "", false),
        ("garbled", "not-a-digest", false),
        ("other", &"0".repeat(64), false),
        ("exact", &anchor, true),
    ];
    for (name, value, kept) in cases {
        let job = self::job(&format!("tools-verify-env-{name}"));
        step_output(&job, "record", &[]);
        let vars: Vec<(&str, &str)> = if name == "unset" {
            Vec::new()
        } else {
            vec![("VELNOR_TOOLS_ANCHOR", value)]
        };
        let verified = step_output(&job, "check", &vars);
        assert_eq!(
            verified.contains("verified=true"),
            kept,
            "{name}: {verified}"
        );
        assert_eq!(discarded(&job), !kept, "{name}");
    }
}
