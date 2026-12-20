// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const LINT_TEST: &[u8] = b"shape = \"lint-test\"\n";

#[test]
fn a_machete_pin_filtered_to_another_os_does_not_enable_the_policy_lane() -> TestResult {
    let mise = |os: &str| {
        format!(
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = {{ MBX_CARGO_SHIM_MODE = \"1\" }}\n\n[tools]\nrust = {{ version = \"1.99.1\", mr_boxington = true }}\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\ncargo-machete = {{ version = \"0.9.1\", os = [\"{os}\"] }}\n"
        )
    };
    let elsewhere = with(&[("mise.toml", &mise("macos"))], None)?;
    assert!(!elsewhere.contains("cargo machete"), "{elsewhere}");
    let here = with(&[("mise.toml", &mise("linux"))], None)?;
    assert!(here.contains("cargo machete"), "{here}");
    let mac = with(
        &[("mise.toml", &mise("macos"))],
        Some(b"runner = \"macos-latest\"\nhosted = true\n"),
    )?;
    assert!(mac.contains("cargo machete"), "{mac}");
    Ok(())
}

#[test]
fn a_machete_pin_reads_mise_os_arch_filters_and_darwin_as_macos() -> TestResult {
    let mise = |os: &str| {
        format!(
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = {{ MBX_CARGO_SHIM_MODE = \"1\" }}\n\n[tools]\nrust = {{ version = \"1.99.1\", mr_boxington = true }}\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\ncargo-machete = {{ version = \"0.9.1\", os = [\"{os}\"] }}\n"
        )
    };
    let linux_arch = with(
        &[("mise.toml", &mise("linux/x64"))],
        Some(b"runner = \"ubuntu-26.04\"\nhosted = true\n"),
    )?;
    assert!(linux_arch.contains("cargo machete"), "{linux_arch}");
    let darwin = with(
        &[("mise.toml", &mise("darwin"))],
        Some(b"runner = \"macos-latest\"\nhosted = true\n"),
    )?;
    assert!(darwin.contains("cargo machete"), "{darwin}");
    Ok(())
}

#[test]
fn draft_pull_requests_skip_every_lane_but_lint_only_when_the_config_says_so() -> TestResult {
    let shape = "shape = \"lint-test\"\n";
    let off = with(&[], Some(shape.as_bytes()))?;
    assert!(!off.contains("draft"), "{off}");
    let on = with(
        &[],
        Some(format!("{shape}skip_draft_pull_requests = true\n").as_bytes()),
    )?;
    let job = |id: &str| {
        let lines: Vec<&str> = on.lines().skip_while(|line| *line != "jobs:").collect();
        let start = lines.iter().position(|line| *line == format!("  {id}:"));
        lines[start.unwrap_or_default() + 1..]
            .iter()
            .take_while(|line| line.starts_with("   "))
            .copied()
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(!job("rust-lint").contains("draft"), "{on}");
    assert!(unquoted(&job("rust-test")).contains(DRAFT), "{on}");
    assert!(!job("required").contains("draft != true"), "{on}");
    Ok(())
}

#[test]
fn the_policy_lane_exists_only_for_a_deny_config_or_a_pinned_machete() -> TestResult {
    let none = with(&[], Some(LINT_TEST))?;
    assert!(!none.contains("  policy:\n"), "{none}");
    let unpinned = with(&[("deny.toml", "")], Some(LINT_TEST));
    assert!(
        unpinned.is_err_and(|error| error.to_string().contains("cargo-deny is not pinned")),
        "a deny.toml without a pinned cargo-deny must be refused"
    );
    let deny = with(
        &[("deny.toml", ""), ("mise.toml", DENY_MISE)],
        Some(LINT_TEST),
    )?;
    assert!(deny.contains("  policy:\n"), "{deny}");
    assert!(
        deny.contains("cargo-deny --config ''deny.toml'' --locked check"),
        "{deny}"
    );
    assert!(!deny.contains("cargo machete"), "{deny}");
    assert!(deny.contains("      - policy\n"), "{deny}");
    let machete = with(
        &[(
            "mise.toml",
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n[tools]\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\ncargo-machete = \"0.9.1\"\n",
        )],
        Some(LINT_TEST),
    )?;
    assert!(machete.contains("  policy:\n"), "{machete}");
    assert!(machete.contains("cargo machete"), "{machete}");
    assert!(!machete.contains("cargo-deny"), "{machete}");
    Ok(())
}

type Case<'a> = (&'a [&'a str], bool, bool, (bool, bool));

#[test]
fn the_policy_tools_run_for_their_own_triggers() -> TestResult {
    let changed = |paths: &[&str]| -> Result<BTreeSet<RepoPath>, Box<dyn std::error::Error>> {
        Ok(paths
            .iter()
            .map(|path| RepoPath::new(*path))
            .collect::<Result<_, _>>()?)
    };
    let both = PolicyTools {
        deny: true,
        machete: true,
        deny_off: false,
        checks: DenyChecks::ALL,
    };
    let cases: [Case<'_>; 11] = [
        (&["README.md"], false, false, (false, false)),
        (&[], false, false, (false, false)),
        (&["Cargo.lock"], false, true, (true, true)),
        (&["crates/a/Cargo.toml"], false, true, (true, true)),
        (&["deny.toml"], false, true, (true, false)),
        (&[".cargo/config.toml"], false, true, (true, true)),
        (
            &["docs/deny.toml.md", "src/Cargo.tomls"],
            false,
            false,
            (false, false),
        ),
        (&["src/lib.rs", "README.md"], false, true, (false, true)),
        (&["docs/example.rs"], false, false, (false, false)),
        (&["mise.toml"], false, false, (false, true)),
        (&[], true, true, (true, true)),
    ];
    for (paths, everything, selected, (deny, machete)) in cases {
        let runs = policy_runs(both, &changed(paths)?, everything, selected);
        assert_eq!((runs.deny, runs.machete), (deny, machete), "{paths:?}");
    }
    let no_tools = policy_runs(
        PolicyTools {
            deny: false,
            machete: false,
            deny_off: false,
            checks: DenyChecks::of(&[]),
        },
        &changed(&["Cargo.lock"])?,
        true,
        true,
    );
    assert_eq!(no_tools, PolicyRuns::default());
    Ok(())
}

#[test]
fn a_source_change_runs_the_policy_lane_when_machete_is_pinned() -> TestResult {
    let changed: BTreeSet<RepoPath> = BTreeSet::from([RepoPath::new("crates/a/src/lib.rs")?]);
    let deny_only = PolicyTools {
        deny: true,
        machete: false,
        deny_off: false,
        checks: DenyChecks::ALL,
    };
    let machete = PolicyTools {
        deny: false,
        machete: true,
        deny_off: false,
        checks: DenyChecks::ALL,
    };
    assert_eq!(
        policy_runs(deny_only, &changed, false, true),
        PolicyRuns::default()
    );
    assert!(policy_runs(machete, &changed, false, true).machete);
    Ok(())
}

#[test]
fn a_deny_config_without_a_pinned_cargo_deny_is_refused() -> TestResult {
    let mut bad = view(&["Cargo.toml"], None)?;
    let deny = RepoPath::new("deny.toml")?;
    bad.tracked_paths.insert(deny.clone());
    bad.files.insert(deny, Vec::new());
    let error = expected_files(&bad).err().map(|error| error.to_string());
    assert!(
        error.is_some_and(|text| text.contains("cargo-deny")),
        "the missing pin must be named"
    );
    Ok(())
}

#[test]
fn a_root_named_policy_cannot_share_a_job_id_with_the_policy_lane() -> TestResult {
    let mut multi = view(&["policy/Cargo.toml", "b/Cargo.toml"], None)?;
    for (path, text) in [("deny.toml", ""), ("mise.toml", DENY_MISE)] {
        let path = RepoPath::new(path)?;
        multi.tracked_paths.insert(path.clone());
        multi.files.insert(path, text.as_bytes().to_vec());
    }
    let text = workflow(&multi)?;
    assert_eq!(text.matches("\n  policy:\n").count(), 1, "{text}");
    assert_eq!(text.matches("\n  rust-policy:\n").count(), 1, "{text}");
    Ok(())
}

#[test]
fn a_draft_run_fails_the_verdict_and_a_conversion_to_draft_starts_a_run() -> TestResult {
    let off = with(&[], None)?;
    assert!(!off.contains("converted_to_draft"), "{off}");
    assert!(off.contains("      - edited\n"), "{off}");
    assert!(!off.contains("draft == true"), "{off}");
    let on = with(&[], Some(b"skip_draft_pull_requests = true\n"))?;
    assert!(on.contains("      - converted_to_draft\n"), "{on}");
    let verdict = on.split("\n  required:\n").nth(1).unwrap_or_default();
    assert!(
        unquoted(verdict).contains("if: ${{ github.event.pull_request.draft == true }}"),
        "{on}"
    );
    Ok(())
}
