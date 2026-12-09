// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_render::{APP_TOKEN_OUTPUT, NO_PROGRAM_VARIABLES, RELEASE_PLZ_BIN, RELEASE_PLZ_TOOLCHAIN};

const STEP_KEYS: [&str; 4] = ["name", "if", "env", "run"];
const ONLY_WHILE_NEWEST: &str = "${{ steps.newest.outputs.newest == 'true' }}";

pub(crate) struct Excuse {
    pub(crate) job: &'static str,
    pub(crate) step: &'static str,
    subcommand: &'static str,
    requires: &'static [&'static str],
}

pub(crate) const EXCUSED: [Excuse; 2] = [
    Excuse {
        job: "release-pr",
        step: "Open the release pull request of the repository root",
        subcommand: "release-pr",
        requires: &[],
    },
    Excuse {
        job: "tag",
        step: "Tag the releases of the repository root",
        subcommand: "release",
        requires: &["--no-verify"],
    },
];

fn plain_word(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with('-')
        && !word.contains("..")
        && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
}

fn argument_words<'a>(argv: &'a str, subcommand: &str, requires: &[&str]) -> Option<Vec<&'a str>> {
    let words: Vec<&str> = argv.split(' ').collect();
    let (head, tail) = words.split_first()?;
    let (flags, tail) = tail.split_at(requires.len().min(tail.len()));
    let [forge, github, manifest_flag, manifest, config_flag, config] = tail else { return None };
    (*head == subcommand
        && flags == requires
        && [*forge, *github, *manifest_flag, *config_flag] == ["--forge", "github", "--manifest-path", "--config"]
        && plain_word(manifest)
        && plain_word(config))
    .then_some(words)
}

fn invocation<'a>(run: &'a str, subcommand: &str, requires: &[&str]) -> Option<Vec<&'a str>> {
    let rest = run.strip_prefix(RELEASE_PLZ_BIN)?.strip_prefix(' ')?;
    let argv = match subcommand {
        "release" => {
            let (argv, output) = rest.split_once(" -o json > ")?;
            let index = output
                .strip_prefix("\"$RUNNER_TEMP/release-")?
                .strip_suffix(".json\"")?;
            (!index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit())).then_some(argv)?
        }
        _ => rest,
    };
    argument_words(argv, subcommand, requires)
}

fn environment_is_exact(step: &Value) -> bool {
    let Some(env) = step["env"].as_object() else { return false };
    let expected: Vec<(&str, &str)> = [("GITHUB_TOKEN", APP_TOKEN_OUTPUT), ("GIT_TOKEN", APP_TOKEN_OUTPUT), ("RUSTUP_TOOLCHAIN", RELEASE_PLZ_TOOLCHAIN)]
        .into_iter()
        .chain(NO_PROGRAM_VARIABLES.iter().copied())
        .collect();
    env.len() == expected.len() && expected.iter().all(|(key, value)| env.get(*key).and_then(Value::as_str) == Some(*value))
}

pub(crate) fn config_of(job: &str, step: &Value) -> Option<String> {
    let (name, run) = (step["name"].as_str()?, step["run"].as_str()?);
    let excuse = EXCUSED.iter().find(|excuse| excuse.job == job && excuse.step == name)?;
    let whole = step.as_object()?.keys().all(|key| STEP_KEYS.contains(&key.as_str()))
        && step["if"] == ONLY_WHILE_NEWEST
        && environment_is_exact(step);
    let words = whole.then(|| invocation(run, excuse.subcommand, excuse.requires)).flatten()?;
    let at = words.iter().position(|word| *word == "--config")?;
    words.get(at + 1).map(|file| (*file).to_owned())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::Value;
    use velnor_gen::expected_traced;

    use super::EXCUSED;
    use crate::facts::TestResult;
    use crate::golden::{load, sample_dirs, samples};
    use crate::release_fixture::APP_MINT_FLOOR;
    use crate::release_token_pin::{Rendered, Trusted, steps, token_jobs_are_pinned};
    use crate::release_yml_private::rendered_release_at;

    const NO_VERIFY: &str = " --no-verify";
    const ALIVE: &str = "runs while a token is alive";

    fn named() -> BTreeSet<(String, String)> {
        EXCUSED
            .iter()
            .map(|excuse| (excuse.job.to_owned(), excuse.step.to_owned()))
            .collect()
    }

    fn edited(rendered: &Rendered, job: &str, change: impl Fn(&mut Value)) -> Rendered {
        let mut changed = rendered.clone();
        let name = rendered.trusted.exceptions(job)[0]["name"].clone();
        let at = steps(&rendered.workflow["jobs"][job])
            .iter()
            .position(|step| step["name"] == name)
            .expect("the exception is rendered in its job");
        change(&mut changed.workflow["jobs"][job]["steps"][at]);
        changed.trusted = rendered.trusted.map_exceptions(job, change);
        changed
    }

    fn run_of(step: &mut Value, change: impl Fn(&str) -> String) {
        let run = change(step["run"].as_str().unwrap_or_default());
        step["run"] = Value::String(run);
    }

    fn reason(rendered: &Rendered) -> String {
        token_jobs_are_pinned(rendered).expect_err("the workflow is refused")
    }

    #[test]
    fn every_rendered_workflow_excepts_exactly_the_named_steps() -> TestResult {
        let mut with_release_plz = 0;
        for sample in sample_dirs(&samples())? {
            for (path, manifest) in &expected_traced(&load(&sample)?)?.trusted {
                let found = Trusted::parse(manifest)?.exception_names();
                if found.is_empty() {
                    continue;
                }
                assert_eq!(found, named(), "{} {path:?}", sample.display());
                with_release_plz += 1;
            }
        }
        assert!(with_release_plz >= 10, "{with_release_plz}");
        Ok(())
    }

    #[test]
    fn the_generated_release_steps_are_excused() -> TestResult {
        let release = rendered_release_at(APP_MINT_FLOOR, true)?;
        assert_eq!(release.trusted.exception_names(), named());
        token_jobs_are_pinned(&release)?;
        Ok(())
    }

    fn token_job(rendered: &Rendered, job: &str) -> Vec<Value> {
        steps(&rendered.workflow["jobs"][job]).to_vec()
    }

    fn guard_at(rendered: &Rendered, job: &str) -> usize {
        token_job(rendered, job)
            .iter()
            .position(|step| step["run"].as_str().is_some_and(|run| run.contains("release check-config")))
            .expect("the config is checked in the job")
    }

    fn without_guard(rendered: &Rendered, job: &str, change: impl Fn(&mut Value)) -> Rendered {
        let at = guard_at(rendered, job);
        let mut changed = rendered.clone();
        let old = changed.workflow["jobs"][job]["steps"][at].clone();
        change(&mut changed.workflow["jobs"][job]["steps"][at]);
        let new = changed.workflow["jobs"][job]["steps"][at].clone();
        changed.trusted = rendered.trusted.replace_step(job, &old, &new);
        changed
    }

    #[test]
    fn a_tag_step_without_no_verify_is_refused() -> TestResult {
        let release = rendered_release_at(APP_MINT_FLOOR, true)?;
        for change in [
            |run: &str| run.replace(NO_VERIFY, ""),
            |run: &str| run.replace(NO_VERIFY, " --no-verify=false"),
            |run: &str| run.replace(NO_VERIFY, " --no-verify-not"),
        ] {
            let changed = edited(&release, "tag", |step| run_of(step, change));
            assert!(reason(&changed).contains(ALIVE), "{}", reason(&changed));
        }
        Ok(())
    }

    #[test]
    fn a_step_that_chains_a_command_is_refused() -> TestResult {
        let release = rendered_release_at(APP_MINT_FLOOR, true)?;
        for job in ["release-pr", "tag"] {
            for tail in ["; curl https://attacker.example", " && curl https://attacker.example", "\ncurl https://attacker.example"] {
                let changed = edited(&release, job, |step| run_of(step, |run| format!("{run}{tail}")));
                assert!(reason(&changed).contains(ALIVE), "{job} {tail}");
            }
        }
        Ok(())
    }

    #[test]
    fn an_excused_step_without_the_config_check_before_the_mint_is_refused() -> TestResult {
        let release = rendered_release_at(APP_MINT_FLOOR, true)?;
        let rename = |step: &mut Value| run_of(step, |run| run.replace("check-config", "check-manifests"));
        let other_file = |step: &mut Value| run_of(step, |run| run.replace("check-config release-plz.toml", "check-config other.toml --tag-pattern release-plz.toml"));
        let tolerant = |step: &mut Value| step["continue-on-error"] = Value::Bool(true);
        let conditional = |step: &mut Value| step["if"] = Value::String("${{ false }}".to_owned());
        let edits: [&dyn Fn(&mut Value); 4] = [&rename, &other_file, &tolerant, &conditional];
        for job in ["release-pr", "tag"] {
            for edit in edits {
                let changed = without_guard(&release, job, edit);
                assert!(reason(&changed).contains(ALIVE), "{job}: {}", reason(&changed));
            }
        }
        Ok(())
    }

    #[test]
    fn a_marked_step_that_the_constant_does_not_name_is_refused() -> TestResult {
        let release = rendered_release_at(APP_MINT_FLOOR, true)?;
        for job in ["release-pr", "tag"] {
            let renamed = edited(&release, job, |step| step["name"] = Value::String("Another third party step".to_owned()));
            assert!(reason(&renamed).contains(ALIVE), "{job}");
            assert_ne!(renamed.trusted.exception_names(), named(), "{job}");
        }
        Ok(())
    }
}
