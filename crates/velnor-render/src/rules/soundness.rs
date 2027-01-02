// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::command::{
    argv_oxc_threads_over_cap, argv_runs_oxc, argv_sets_sccache, env_get, env_sets_sccache,
    gitleaks_unhardened, mentions_prettier, merge_env, runs_oxc, shell_commands, truthy_value,
};
use crate::rules::{RenderedJob, Rule, RuleViolation, Value};

fn env_text(value: &Value) -> String {
    match value {
        Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => text.clone(),
        Value::Int(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
    }
}

fn env_strings(env: &[(String, Value)]) -> Vec<(String, String)> {
    env.iter()
        .map(|(key, value)| (key.clone(), env_text(value)))
        .collect()
}

fn expected_env(bun_env: &[(String, String)]) -> Vec<(&'static str, String)> {
    [
        ("TSRS_FAST", "0"),
        ("OXLINT_THREADS", "4"),
        ("RAYON_NUM_THREADS", "4"),
    ]
    .into_iter()
    .map(|(key, default)| {
        let value = bun_env
            .iter()
            .find(|(name, _)| name == key)
            .map_or_else(|| default.to_owned(), |(_, value)| value.clone());
        (key, value)
    })
    .collect()
}

fn thread_cap(expected: &[(&'static str, String)]) -> u16 {
    expected
        .iter()
        .find(|(key, _)| *key == "OXLINT_THREADS")
        .and_then(|(_, value)| value.parse::<u16>().ok())
        .filter(|cap| (1..=64).contains(cap))
        .unwrap_or(4)
}

pub(super) fn soundness_violations(
    job: &RenderedJob,
    bun_env: &[(String, String)],
) -> Vec<RuleViolation> {
    let expected = expected_env(bun_env);
    let cap = thread_cap(&expected);
    let mut found = Vec::new();
    let mut push = |step: usize, rule: Rule| {
        let violation = RuleViolation {
            job: job.id.clone(),
            step,
            rule,
        };
        if !found.contains(&violation) {
            found.push(violation);
        }
    };
    if job.timeout_minutes > 1440 || (job.timeout_minutes == 0 && !job.steps.is_empty()) {
        push(0, Rule::TimeoutOutOfRange(job.timeout_minutes));
    }
    check_env(&mut push, 0, &env_strings(&job.env), true);
    let job_env = env_strings(&job.env);
    let job_runs_oxc = job
        .steps
        .iter()
        .any(|step| step.run.as_deref().is_some_and(runs_oxc));
    for (index, step) in job.steps.iter().enumerate() {
        let step_env = env_strings(&step.env);
        check_env(&mut push, index, &step_env, false);
        let Some(run) = step.run.as_deref() else {
            continue;
        };
        let base = merge_env(&job_env, &step_env);
        let mut exported: Vec<(String, String)> = Vec::new();
        let mut prettier = false;
        let gitleaks = gitleaks_unhardened(run);
        for command in shell_commands(run) {
            check_env(&mut push, index, &command.env, false);
            let inline = merge_env(&exported, &command.env);
            if argv_sets_sccache(&command.argv) {
                push(index, Rule::SccacheWrapper { job_level: false });
            }
            let line = command.argv.join(" ");
            if mentions_prettier(&line) {
                prettier = true;
            }
            if job_runs_oxc && argv_runs_oxc(&command.argv) {
                let effective = merge_env(&base, &inline);
                for (key, wanted) in &expected {
                    if env_get(&effective, key) != Some(wanted.as_str()) {
                        push(
                            index,
                            Rule::MissingTsrsSoundness {
                                key,
                                expected: wanted.clone(),
                            },
                        );
                    }
                }
                if let Some(threads) = argv_oxc_threads_over_cap(&command.argv, cap) {
                    push(
                        index,
                        Rule::OxcThreadsExceedCap {
                            value: threads,
                            cap,
                        },
                    );
                }
            }
            if command.exported {
                exported = merge_env(&exported, &command.env);
            }
        }
        if prettier {
            push(index, Rule::PrettierFormatter);
        }
        if gitleaks {
            push(index, Rule::GitleaksWithoutIgnoreAllow);
        }
    }
    found
}

fn check_env(
    push: &mut impl FnMut(usize, Rule),
    step: usize,
    env: &[(String, String)],
    job_level: bool,
) {
    if env_sets_sccache(env) {
        push(step, Rule::SccacheWrapper { job_level });
    }
    for (key, value) in env {
        if key.eq_ignore_ascii_case("MBX_LINKER")
            && velnor_model::RustCiConfig::parse_linker(value).is_none()
        {
            push(step, Rule::InvalidMbxLinker(value.clone()));
        }
        if key.eq_ignore_ascii_case("TSRS_FAST") && truthy_value(value) {
            push(
                step,
                Rule::MissingTsrsSoundness {
                    key: "TSRS_FAST",
                    expected: "0".to_owned(),
                },
            );
        }
        if key.eq_ignore_ascii_case("OXLINT_TSRS_FAST") && truthy_value(value) {
            push(
                step,
                Rule::MissingTsrsSoundness {
                    key: "OXLINT_TSRS_FAST",
                    expected: "0".to_owned(),
                },
            );
        }
    }
}

#[cfg(test)]
mod soundness_tests {
    use crate::rules::{RenderedJob, RenderedStep, RenderedWorkflow, Rule, Value, check_rules};

    fn job(id: &str, env: Vec<(&str, &str)>, run: &str) -> RenderedJob {
        RenderedJob {
            id: id.to_owned(),
            timeout_minutes: 30,
            env: env
                .into_iter()
                .map(|(key, value)| (key.to_owned(), Value::Text(value.to_owned())))
                .collect(),
            steps: vec![RenderedStep {
                name: "Step".to_owned(),
                run: Some(run.to_owned()),
                ..RenderedStep::generated()
            }],
            ..RenderedJob::default()
        }
    }

    fn rules_of(job: RenderedJob) -> Vec<Rule> {
        match check_rules(&RenderedWorkflow { jobs: vec![job] }) {
            Ok(()) => Vec::new(),
            Err(violations) => violations
                .into_iter()
                .map(|violation| violation.rule)
                .collect(),
        }
    }

    fn missing(key: &'static str, expected: &str) -> Rule {
        Rule::MissingTsrsSoundness {
            key,
            expected: expected.to_owned(),
        }
    }

    #[test]
    fn sccache_wrapper_in_env_or_run_is_refused() {
        assert_eq!(
            rules_of(job("j", vec![("RUSTC_WRAPPER", "sccache")], "cargo clippy")),
            vec![Rule::SccacheWrapper { job_level: true }]
        );
        assert_eq!(
            rules_of(job("j", vec![], "RUSTC_WRAPPER=sccache cargo test")),
            vec![Rule::SccacheWrapper { job_level: false }]
        );
        assert_eq!(
            rules_of(job("j", vec![("RUSTC_WRAPPER", "mbx")], "cargo test")),
            Vec::new()
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "env -C /tmp -S'RUSTC_WRAPPER=sccache' cargo test"
            )),
            vec![Rule::SccacheWrapper { job_level: false }]
        );
    }

    #[test]
    fn prettier_and_unhardened_gitleaks_are_refused() {
        assert_eq!(
            rules_of(job("j", vec![], "bunx prettier --check .")),
            vec![Rule::PrettierFormatter]
        );
        assert_eq!(
            rules_of(job("j", vec![], "gitleaks detect --source .")),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "gitleaks detect --source . --ignore-gitleaks-allow"
            )),
            Vec::new()
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "gitleaks detect --diff HEAD~1 --ignore-gitleaks-allow"
            )),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job("j", vec![], "mise exec -- gitleaks git .")),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job("j", vec![], "bash -c 'gitleaks git .'")),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "sudo gitleaks git . --ignore-gitleaks-allow"
            )),
            Vec::new()
        );
        assert_eq!(
            rules_of(job(
                "j",
                vec![],
                "docker run --rm ghcr.io/gitleaks/gitleaks:latest git ."
            )),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job("j", vec![], "bash -c'gitleaks git .'")),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        assert_eq!(
            rules_of(job("j", vec![], "echo 'gitleaks git .' > /tmp/scan.sh")),
            vec![Rule::GitleaksWithoutIgnoreAllow]
        );
        for run in ["# gitleaks git .", "echo gitleaks git ."] {
            assert_eq!(rules_of(job("j", vec![], run)), Vec::new(), "{run}");
        }
        assert!(
            !rules_of(job("j", vec![], "echo 'gitleaks git .' | cat"))
                .contains(&Rule::GitleaksWithoutIgnoreAllow)
        );
    }

    #[test]
    fn oxlint_and_tsrs_jobs_need_the_thread_and_soundness_env() {
        let running = "bunx oxlint --threads=4 .";
        let missing_rules: Vec<Rule> = rules_of(job("j", vec![], running));
        assert_eq!(
            missing_rules,
            vec![
                missing("TSRS_FAST", "0"),
                missing("OXLINT_THREADS", "4"),
                missing("RAYON_NUM_THREADS", "4"),
            ]
        );
        let env = vec![
            ("TSRS_FAST", "0"),
            ("OXLINT_THREADS", "4"),
            ("RAYON_NUM_THREADS", "4"),
        ];
        assert_eq!(rules_of(job("j", env, running)), Vec::new());
        for inert in [
            "# oxlint is installed separately",
            "echo 'oxlint --threads=64 .'",
            "true # oxlint --threads=64 .",
            "bash -c 'echo oxlint .'",
        ] {
            assert_eq!(rules_of(job("j", vec![], inert)), Vec::new(), "{inert}");
        }
        for wrapped in [
            "bash -c 'oxlint --threads=4 .'",
            "sudo oxlint --threads=4 .",
            "python -c 'os.system(\"oxlint .\")'",
        ] {
            assert_eq!(
                rules_of(job("j", vec![], wrapped)),
                missing_rules,
                "{wrapped}"
            );
        }
    }

    #[test]
    fn mbx_linker_must_use_a_valid_mbx_2_7_1_selector() {
        for bad in ["mold", "wild", "ld", "path:relative/mold", "mold@latest"] {
            assert_eq!(
                rules_of(job("j", vec![("MBX_LINKER", bad)], "cargo test")),
                vec![Rule::InvalidMbxLinker(bad.to_owned())],
                "{bad}"
            );
        }
        for good in [
            "rust-lld",
            "system",
            "mold@2.42.0",
            "wild@0.10.0",
            "path:/opt/bin/mold",
        ] {
            assert_eq!(
                rules_of(job("j", vec![("MBX_LINKER", good)], "cargo test")),
                Vec::new(),
                "{good}"
            );
        }
        let mut step_level = job("j", vec![], "cargo test");
        step_level.steps[0]
            .env
            .push(("MBX_LINKER".to_owned(), Value::Text("mold".to_owned())));
        assert_eq!(
            rules_of(step_level),
            vec![Rule::InvalidMbxLinker("mold".to_owned())]
        );
    }

    #[test]
    fn timeout_over_a_day_is_refused() {
        let mut producer = job("producer", vec![], "echo ok");
        producer.timeout_minutes = 375;
        assert_eq!(rules_of(producer), Vec::new());
        let mut long = job("long", vec![], "echo ok");
        long.timeout_minutes = 1441;
        assert_eq!(rules_of(long), vec![Rule::TimeoutOutOfRange(1441)]);
        let mut zero = job("zero", vec![], "echo ok");
        zero.timeout_minutes = 0;
        assert_eq!(rules_of(zero), vec![Rule::TimeoutOutOfRange(0)]);
        assert!(
            crate::rules::check_rules(&crate::rules::RenderedWorkflow {
                jobs: vec![crate::rules::RenderedJob::default()],
            })
            .is_ok()
        );
    }
}
