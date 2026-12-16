// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pinned_generator_guard::{committed, pinned_generator_gaps};
use crate::trust_mutants::{accepted_report, keys, mutants};
use crate::yaml_tree::document;

const VERIFY: &str = "\"$RUNNER_TEMP/velnor-gen\" --root . check --verify-release";
const SHA_CHECK: &str = "sha256sum --check --status";
const GATE_JOB: &str = "  pinned-generator:\n    name: Pinned generator\n";
const TRIGGER: &str = "  pull_request:\n    types:\n";
const CHECK_WITHOUT_FLAG: &str = "\"$RUNNER_TEMP/velnor-gen\" --root . check";

fn line(text: &str) -> String {
    format!("          {text}\n")
}

fn weakenings() -> Vec<(&'static str, String, String)> {
    vec![
        ("verify || true", VERIFY.into(), format!("{VERIFY} || true")),
        ("sha256 check || true", SHA_CHECK.into(), format!("{SHA_CHECK} || true")),
        ("job shell without -e", "        shell: bash -e {0}\n".into(), "        shell: bash {0}\n".into()),
        (
            "needs a job that never runs",
            GATE_JOB.into(),
            format!("  never:\n    if: false\n    runs-on: ubuntu-26.04\n    steps:\n      - run: true\n{GATE_JOB}    needs: never\n"),
        ),
        (
            "pull_request types narrowed",
            format!("{TRIGGER}      - opened\n      - edited\n      - synchronize\n      - reopened\n      - ready_for_review\n"),
            format!("{TRIGGER}      - closed\n"),
        ),
        ("pull_request paths that match nothing", TRIGGER.into(), "  pull_request:\n    paths:\n      - does-not-exist\n    types:\n".into()),
        ("pull_request branches that match nothing", TRIGGER.into(), "  pull_request:\n    branches:\n      - does-not-exist\n    types:\n".into()),
        ("verify only in a comment", line(VERIFY), format!("{}{}", line(&format!("# {VERIFY}")), line(CHECK_WITHOUT_FLAG))),
        ("verify only in an echo", line(VERIFY), format!("{}{}", line(&format!("echo '{VERIFY}'")), line(CHECK_WITHOUT_FLAG))),
        ("verify after exit 0", line(VERIFY), format!("{}{}", line("exit 0"), line(VERIFY))),
        ("workflow env BASH_ENV", "env:\n  ACTIONS_ID_TOKEN_REQUEST_TOKEN".into(), "env:\n  BASH_ENV: /tmp/x\n  ACTIONS_ID_TOKEN_REQUEST_TOKEN".into()),
        ("workflow defaults shell", "cache-mode: read\n".into(), "cache-mode: read\ndefaults:\n  run:\n    shell: bash {0}\n".into()),
        ("workflow permissions widened", "permissions:\n  contents: read\ncache-mode".into(), "permissions:\n  contents: write\ncache-mode".into()),
        ("workflow concurrency never cancels", "cancel-in-progress: ${{ github.event_name == 'pull_request' }}".into(), "cancel-in-progress: false".into()),
    ]
}

#[test]
fn each_way_to_weaken_the_pinned_generator_job_is_a_named_gap() -> TestResult {
    let text = committed()?;
    for (name, from, to) in weakenings() {
        assert!(text.contains(&from), "{name}: site missing");
        let gaps = pinned_generator_gaps(&document(&text.replacen(&from, &to, 1))?);
        assert!(
            gaps.iter().any(|gap| gap.contains("pinned-generator") || gap.contains("workflow")),
            "pinned-generator weakening {name:?} was accepted: gaps = {gaps:?}"
        );
    }
    Ok(())
}

#[test]
fn every_single_value_change_in_the_job_and_the_triggers_is_a_gap() -> TestResult {
    let workflow = document(&committed()?)?;
    let roots = [keys(&["jobs", "pinned-generator"]), keys(&["on"]), keys(&["env"]), keys(&["permissions"]), keys(&["concurrency"])];
    let all = mutants(&workflow, &roots);
    assert!(all.len() > 100, "{}", all.len());
    let accepted: Vec<String> = all
        .iter()
        .filter(|(_, mutant)| pinned_generator_gaps(mutant).is_empty())
        .map(|(name, _)| name.clone())
        .collect();
    assert!(accepted.is_empty(), "{}", accepted_report(all.len(), &accepted, "pinned-generator mutations"));
    Ok(())
}

#[test]
fn editing_or_adding_another_job_does_not_change_the_verdict() -> TestResult {
    let text = committed()?;
    let site = "bash scripts/install-secret-scanners.sh \"$RUNNER_TEMP/secret-scanners\"";
    assert!(text.contains(site));
    let edited = text.replacen(site, &format!("{site} --verbose"), 1);
    let added = format!("{text}  extra:\n    runs-on: ubuntu-26.04\n    steps:\n      - run: true\n");
    for workflow in [edited, added] {
        assert_ne!(workflow, text);
        assert_eq!(pinned_generator_gaps(&document(&workflow)?), Vec::<String>::new());
    }
    Ok(())
}
