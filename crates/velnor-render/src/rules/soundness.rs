// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! `v30.0` soundness guards on a rendered job: no `sccache` compiler wrapper,
//! no `prettier`, no `gitleaks` without `--ignore-gitleaks-allow`, a bounded
//! timeout, a valid mbx 2.7.1 linker selector, and the Oxc thread/soundness
//! environment on jobs that run `oxlint`/`tsrs`.

use crate::rules::{RenderedJob, Rule, RuleViolation, Value};

/// `v30.0` soundness guards on a rendered job: no `sccache` compiler wrapper,
/// no `prettier`, no `gitleaks` without `--ignore-gitleaks-allow`, a bounded
/// timeout, a valid `MBX_LINKER` selector, and the Oxc thread/soundness
/// environment on jobs that run `oxlint`/`tsrs`.
pub(super) fn soundness_violations(job: &RenderedJob) -> Vec<RuleViolation> {
    let mut found = Vec::new();
    let mut push = |step: usize, rule: Rule| {
        found.push(RuleViolation {
            job: job.id.clone(),
            step,
            rule,
        });
    };
    if job.timeout_minutes > 1440 || (job.timeout_minutes == 0 && !job.steps.is_empty()) {
        push(0, Rule::TimeoutOutOfRange(job.timeout_minutes));
    }
    if env_has_sccache(&job.env) {
        push(0, Rule::SccacheWrapper { job_level: true });
    }
    for selector in invalid_mbx_linkers(&job.env) {
        push(0, Rule::InvalidMbxLinker(selector));
    }
    if job_runs_oxlint(job) {
        for (key, wanted) in [
            ("TSRS_FAST", "0"),
            ("OXLINT_THREADS", "4"),
            ("RAYON_NUM_THREADS", "4"),
        ] {
            if env_value(&job.env, key).as_deref() != Some(wanted) {
                push(0, Rule::MissingTsrsSoundness(key));
            }
        }
    }
    for (index, step) in job.steps.iter().enumerate() {
        if env_has_sccache(&step.env) {
            push(index, Rule::SccacheWrapper { job_level: false });
        }
        for selector in invalid_mbx_linkers(&step.env) {
            push(index, Rule::InvalidMbxLinker(selector));
        }
        let Some(run) = step.run.as_deref() else {
            continue;
        };
        if run_has_sccache(run) {
            push(index, Rule::SccacheWrapper { job_level: false });
        }
        if mentions_word(run, "prettier") {
            push(index, Rule::PrettierFormatter);
        }
        if gitleaks_scan(run)
            && (!run.contains("--ignore-gitleaks-allow") || diff_only_gitleaks(run))
        {
            push(index, Rule::GitleaksWithoutIgnoreAllow);
        }
    }
    found
}

fn invalid_mbx_linkers(env: &[(String, Value)]) -> Vec<String> {
    env.iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case("MBX_LINKER"))
        .map(|(_, value)| env_text(value))
        .filter(|selector| velnor_model::RustCiConfig::parse_linker(selector).is_none())
        .collect()
}

fn job_runs_oxlint(job: &RenderedJob) -> bool {
    job.steps.iter().any(|step| {
        step.run.as_deref().is_some_and(|run| {
            ["tsrs", "oxlint", "oxlint-tsgolint"]
                .iter()
                .any(|word| mentions_word(run, word))
        })
    })
}

fn env_has_sccache(env: &[(String, Value)]) -> bool {
    env.iter().any(|(key, value)| {
        let upper = key.to_ascii_uppercase();
        (upper == "RUSTC_WRAPPER" || upper == "RUSTC_WORKSPACE_WRAPPER")
            && is_sccache_value(&env_text(value))
    })
}

fn run_has_sccache(run: &str) -> bool {
    let lower = run.to_ascii_lowercase();
    [
        "rustc_wrapper=sccache",
        "rustc_wrapper=\"sccache",
        "rustc_wrapper='sccache",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn is_sccache_value(value: &str) -> bool {
    value
        .split_whitespace()
        .next()
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("sccache") || name.eq_ignore_ascii_case("sccache.exe")
        })
}

fn env_text(value: &Value) -> String {
    match value {
        Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => text.clone(),
        Value::Int(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
    }
}

fn env_value(env: &[(String, Value)], key: &str) -> Option<String> {
    env.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| env_text(value))
}

fn mentions_word(command: &str, word: &str) -> bool {
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.')))
        .any(|token| {
            token == word
                || token
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name == word || name.starts_with(&format!("{word}-")))
        })
}

/// True when a gitleaks command asks for a diff-only scan (`--diff`, `--staged`,
/// `--pre-commit`); `--diff-merges` is a git log option and does not count.
fn diff_only_gitleaks(command: &str) -> bool {
    command.split_whitespace().any(|token| {
        let token = token.trim_matches(|c| c == '"' || c == '\'');
        token == "--diff"
            || token == "--staged"
            || token == "--pre-commit"
            || token.starts_with("--diff=")
    })
}

/// True when a command actually runs a gitleaks scan, not `gitleaks version`.
fn gitleaks_scan(command: &str) -> bool {
    let mut tokens = command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.' | '=')))
        .filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        if token == "gitleaks" || token.ends_with("/gitleaks") {
            return tokens.next().is_some_and(|next| {
                matches!(next, "git" | "dir" | "detect" | "protect" | "stdin")
            });
        }
    }
    false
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
    }

    #[test]
    fn oxlint_and_tsrs_jobs_need_the_thread_and_soundness_env() {
        let running = "bunx oxlint --threads=4 .";
        let missing: Vec<Rule> = rules_of(job("j", vec![], running));
        assert_eq!(
            missing,
            vec![
                Rule::MissingTsrsSoundness("TSRS_FAST"),
                Rule::MissingTsrsSoundness("OXLINT_THREADS"),
                Rule::MissingTsrsSoundness("RAYON_NUM_THREADS"),
            ]
        );
        let env = vec![
            ("TSRS_FAST", "0"),
            ("OXLINT_THREADS", "4"),
            ("RAYON_NUM_THREADS", "4"),
        ];
        assert_eq!(rules_of(job("j", env, running)), Vec::new());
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
