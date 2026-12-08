// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};
use crate::weaken_scope::{facts, introduced_files, named};

const NEXTEST: &str = ".config/nextest.toml";

#[test]
fn profile_retries_a_passing_slow_timeout_and_extra_run_args_are_named() -> TestResult {
    let named = named(
        &[(
            NEXTEST,
            "[profile.ci]\nretries = 2\nslow-timeout = { period = \"60s\", on-timeout = \"pass\" }\n\n[profile.default]\nretries = 0\nslow-timeout = \"60s\"\n\n[profile.other]\nretries = 5\n\n[[profile.default.overrides]]\nfilter = \"test(a)\"\nrun-extra-args = [\"--skip\", \"a\"]\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            ".config/nextest.toml: profile.ci retries = 2: retries every test in profile.ci using Nextest's flaky-result policy",
            ".config/nextest.toml: profile.ci slow-timeout = { on-timeout = \"pass\", period = \"60s\" }: counts a test that times out as passed",
            ".config/nextest.toml: profile.default.overrides filter = \"test(a)\" run-extra-args = [\"--skip\", \"a\"]: passes extra arguments to the test binaries matching \"test(a)\"",
        ]
    );
    Ok(())
}

#[test]
fn swapping_the_command_of_a_run_wrapper_is_new() -> TestResult {
    let wrapper = |command: &str| {
        format!(
            "[scripts.wrapper.skip]\ncommand = \"{command}\"\n\n[[profile.default.scripts]]\nfilter = \"all()\"\nrun-wrapper = \"skip\"\n"
        )
    };
    let facts = facts(&[(NEXTEST, &wrapper("exit 0"))])?;
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, &wrapper("env"))])?,
        [NEXTEST]
    );
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, &wrapper("exit 0"))])?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn two_unnamed_test_targets_with_tests_off_are_both_new() -> TestResult {
    let manifest = |paths: &[&str]| {
        let targets: Vec<String> = paths
            .iter()
            .map(|path| format!("\n[[test]]\npath = \"{path}\"\ntest = false\n"))
            .collect();
        format!("[package]\nname = \"bar\"\n{}", targets.concat())
    };
    let manifest_path = "crates/foo/Cargo.toml";
    let facts = facts(&[(manifest_path, &manifest(&["a.rs", "b.rs"]))])?;
    assert_eq!(facts.weakenings.len(), 2, "{:?}", facts.weakenings);
    assert_eq!(
        introduced_files(
            &facts,
            &[manifest_path],
            &[(manifest_path, &manifest(&["a.rs"]))]
        )?,
        [manifest_path]
    );
    Ok(())
}

#[test]
fn two_test_targets_with_neither_name_nor_path_are_named_under_distinct_keys() -> TestResult {
    let named = named(
        &[(
            "crates/foo/Cargo.toml",
            "[package]\nname = \"bar\"\n\n[[test]]\ntest = false\n\n[[test]]\ntest = false\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            "crates/foo/Cargo.toml: [[test]] name = \"unnamed #0\" test = false: leaves the test target unnamed #0 of bar out of the test run",
            "crates/foo/Cargo.toml: [[test]] name = \"unnamed #1\" test = false: leaves the test target unnamed #1 of bar out of the test run",
        ]
    );
    Ok(())
}

#[test]
fn a_test_target_with_only_a_path_is_named_by_its_path() -> TestResult {
    let named = named(
        &[(
            "crates/foo/Cargo.toml",
            "[package]\nname = \"bar\"\n\n[[test]]\npath = \"tests/x.rs\"\ntest = false\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            "crates/foo/Cargo.toml: [[test]] name = \"tests/x.rs\" test = false: leaves the test target tests/x.rs of bar out of the test run"
        ]
    );
    Ok(())
}

#[test]
fn an_override_that_passes_a_slow_timeout_and_a_table_form_profile_retry_are_named() -> TestResult {
    let named = named(
        &[(
            NEXTEST,
            "[[profile.default.overrides]]\nfilter = \"test(slow)\"\nslow-timeout = { period = \"1s\", on-timeout = \"pass\" }\n\n[profile.default]\nretries = { backoff = \"fixed\", count = 2 }\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            ".config/nextest.toml: profile.default retries = { backoff = \"fixed\", count = 2 }: retries every test in profile.default using Nextest's flaky-result policy",
            ".config/nextest.toml: profile.default.overrides filter = \"test(slow)\" slow-timeout = { on-timeout = \"pass\", period = \"1s\" }: counts a test matching \"test(slow)\" that times out as passed",
        ]
    );
    Ok(())
}

#[test]
fn an_inherited_weakening_is_named_without_flagging_a_safe_inherited_setting() -> TestResult {
    let named = named(
        &[(
            NEXTEST,
            "[profile.default]\nslow-timeout = \"60s\"\n\n[profile.base]\ninherits = \"default\"\nretries = 2\n\n[profile.ci]\ninherits = \"base\"\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            ".config/nextest.toml: profile.base retries = 2 inherited by profile.ci: retries every test in profile.base using Nextest's flaky-result policy"
        ]
    );
    Ok(())
}

#[test]
fn inherited_override_precedence_keeps_only_the_uncovered_setting() -> TestResult {
    let named = named(
        &[(
            NEXTEST,
            "[profile.base]\ninherits = \"default\"\n\n[[profile.base.overrides]]\nfilter = \"test(x)\"\nretries = 3\nslow-timeout = { period = \"1s\", on-timeout = \"pass\" }\n\n[profile.ci]\ninherits = \"base\"\n\n[[profile.ci.overrides]]\nretries = 0\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            ".config/nextest.toml: profile.base.overrides filter = \"test(x)\" slow-timeout = { on-timeout = \"pass\", period = \"1s\" }: counts a test matching \"test(x)\" that times out as passed"
        ]
    );
    Ok(())
}

#[test]
fn inherited_overrides_follow_first_match_order() -> TestResult {
    let detect_named = |entries: &str| {
        named(
            &[(
                NEXTEST,
                &format!(
                    "[profile.ci]\ninherits = \"base\"\n\n[profile.base]\noverrides = [{entries}]\n"
                ),
            )],
            false,
        )
    };
    assert_eq!(
        detect_named("{ filter = 'test(x)', retries = 3 }, { filter = 'test(x)', retries = 0 }")?,
        [
            ".config/nextest.toml: profile.base.overrides filter = \"test(x)\" retries = 3 inherited by profile.ci: retries the tests matching \"test(x)\" using Nextest's flaky-result policy"
        ]
    );
    assert_eq!(
        detect_named("{ filter = 'test(x)', retries = 0 }, { filter = 'test(x)', retries = 3 }")?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn platform_override_default_filters_are_named() -> TestResult {
    let named = named(
        &[(
            NEXTEST,
            "[[profile.default.overrides]]\nplatform = \"cfg(windows)\"\ndefault-filter = \"not test(win_only)\"\n\n[[profile.ci.overrides]]\nplatform = { host = \"cfg(unix)\", target = \"cfg(unix)\" }\ndefault-filter = \"not test(slow)\"\n\n[[profile.other.overrides]]\nplatform = \"cfg(windows)\"\ndefault-filter = \"none()\"\n\n[[profile.default.overrides]]\nplatform = \"cfg(windows)\"\npriority = 5\n",
        )],
        false,
    )?;
    assert_eq!(
        named,
        [
            ".config/nextest.toml: profile.ci.overrides default-filter = \"not test(slow)\" platform = { host = \"cfg(unix)\", target = \"cfg(unix)\" }: limits a plain nextest run to the tests matching \"not test(slow)\" on the matching platform; Velnor's generated test step ignores it",
            ".config/nextest.toml: profile.default.overrides default-filter = \"not test(win_only)\" platform = \"cfg(windows)\": limits a plain nextest run to the tests matching \"not test(win_only)\" on the matching platform; Velnor's generated test step ignores it",
        ]
    );
    Ok(())
}

#[test]
fn probe_inherited_checked_profile_policy_needs_the_new_helper_floor() -> TestResult {
    let config = "[profile.default]\nretries = 2\n\n[profile.ci]\nflaky-result = \"pass\"\n";
    let named = named(&[(NEXTEST, config)], false)?;
    assert!(named.iter().any(|finding| {
        finding.starts_with(".config/nextest.toml: profile.default retries = 2 inherited by profile.ci flaky-result = \"pass\"")
    }), "{named:?}");
    for (version, refused) in [("0.1.125", true), ("0.1.126", false)] {
        let mut repo = view(&["Cargo.toml"], None)?;
        pin_helper(&mut repo, version)?;
        let path = crate::facts::path(NEXTEST)?;
        repo.tracked_paths.insert(path.clone());
        repo.files.insert(path, config.as_bytes().to_vec());
        let error = workflow(&repo).err().map(|error| format!("{error:?}"));
        assert_eq!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("NextestWeakeningHelperTooOld")),
            refused,
            "{version}: {error:?}"
        );
    }
    Ok(())
}

#[test]
fn probe_private_override_scenarios_are_observable_through_detect() -> TestResult {
    let named_result = |ci: &str| {
        named(
            &[(
                NEXTEST,
                &format!(
                    "[profile.base]\noverrides = [{{ filter = \"test(x)\", retries = 3 }}, {{ filter = \"test(y)\", slow-timeout = {{ period = \"1s\", terminate-after = 1, on-timeout = \"pass\" }} }}]\n\n[profile.ci]\ninherits = \"base\"\n{ci}\n"
                ),
            )],
            false,
        )
    };
    let same_filter = named_result("overrides = [{ filter = \"test(x)\", retries = 0 }]")?;
    assert!(
        !same_filter.iter().any(|finding| {
            finding.contains("profile.base.overrides") && finding.contains("retries")
        }),
        "{same_filter:?}"
    );
    let other_filter = named_result("overrides = [{ filter = \"test(z)\", retries = 0 }]")?;
    assert!(
        other_filter.iter().any(|finding| {
            finding.contains("profile.base.overrides") && finding.contains("retries")
        }),
        "{other_filter:?}"
    );
    let blanket = named_result("overrides = [{ filter = \"all()\", retries = 0 }]")?;
    assert!(
        !blanket.iter().any(|finding| {
            finding.contains("profile.base.overrides") && finding.contains("retries")
        }),
        "{blanket:?}"
    );
    assert!(
        blanket.iter().any(|finding| {
            finding.contains("profile.base.overrides") && finding.contains("slow-timeout")
        }),
        "{blanket:?}"
    );
    Ok(())
}

#[test]
fn probe_flaky_policy_is_not_attached_to_a_shadowed_retry_source() -> TestResult {
    let config = |flaky: &str| {
        format!(
            "[profile.default]\nretries = 2\nflaky-result = \"fail\"\n\n[profile.ci]\nretries = 0\nflaky-result = \"{flaky}\"\n"
        )
    };
    let current = config("pass");
    let facts = facts(&[(NEXTEST, &current)])?;
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, &config("fail"))])?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn probe_shadowed_parent_retry_override_is_not_a_new_weakening() -> TestResult {
    let config = |retries: u8| {
        format!(
            "[profile.base]\ninherits = \"default\"\noverrides = [{{ filter = \"all()\", retries = {retries} }}]\n\n[profile.ci]\ninherits = \"base\"\noverrides = [{{ filter = \"all()\", retries = 1 }}]\n"
        )
    };
    let current = config(4);
    let facts = facts(&[(NEXTEST, &current)])?;
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, &config(3))])?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn inherited_checked_profile_policy_requires_its_helper_floor() -> TestResult {
    let config = |flaky: &str| {
        format!(
            "[profile.default]\nretries = 2\n\n[profile.ci]\nflaky-result = \"{flaky}\"\n"
        )
    };
    let current = config("pass");
    let facts = facts(&[(NEXTEST, &current)])?;
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, &config("fail"))])?,
        [NEXTEST]
    );
    for (version, refused) in [("0.1.125", true), ("0.1.126", false)] {
        let mut repo = view(&["Cargo.toml"], None)?;
        pin_helper(&mut repo, version)?;
        let path = crate::facts::path(NEXTEST)?;
        repo.tracked_paths.insert(path.clone());
        repo.files.insert(path, current.as_bytes().to_vec());
        let error = workflow(&repo).err().map(|error| format!("{error:?}"));
        assert_eq!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("NextestWeakeningHelperTooOld")),
            refused,
            "{version}: {error:?}"
        );
    }
    Ok(())
}

#[test]
fn scalar_flaky_policy_does_not_follow_an_overridden_retry_count() -> TestResult {
    let before = "[profile.default]\nretries = 2\nflaky-result = \"fail\"\n\n[profile.ci]\nretries = 0\nflaky-result = \"fail\"\n";
    let after = "[profile.default]\nretries = 2\nflaky-result = \"fail\"\n\n[profile.ci]\nretries = 0\nflaky-result = \"pass\"\n";
    let facts = facts(&[(NEXTEST, after)])?;
    assert!(facts.weakenings.iter().any(|weakening| {
        weakening.setting == "profile.default retries = 2 flaky-result = \"fail\""
    }));
    assert!(!facts.weakenings.iter().any(|weakening| {
        weakening.setting.contains("inherited by profile.ci")
    }));
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, before)])?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn shadowed_override_retry_does_not_inherit_flaky_policy() -> TestResult {
    let config = |flaky: &str| {
        format!(
            "[profile.default]\nflaky-result = \"fail\"\n\n[[profile.default.overrides]]\nfilter = \"all()\"\nretries = 2\n\n[profile.ci]\nflaky-result = \"{flaky}\"\n\n[[profile.ci.overrides]]\nfilter = \"all()\"\nretries = 0\n"
        )
    };
    let current = config("pass");
    let before = config("fail");
    let facts = facts(&[(NEXTEST, &current)])?;
    let findings = named(&[(NEXTEST, &current)], false)?;
    assert!(findings.iter().any(|finding| {
        finding.starts_with(
            ".config/nextest.toml: profile.default.overrides filter = \"all()\" retries = 2",
        )
    }));
    assert!(!findings.iter().any(|finding| {
        finding.starts_with(
            ".config/nextest.toml: profile.default.overrides filter = \"all()\" retries = 2 inherited by profile.ci",
        )
    }));
    assert_eq!(
        introduced_files(&facts, &[NEXTEST], &[(NEXTEST, &before)])?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn weakening_child_override_shadows_parent_retry_setting() -> TestResult {
    let config = "[profile.base]\ninherits = \"default\"\n\n[[profile.base.overrides]]\nfilter = \"all()\"\nretries = 3\n\n[profile.ci]\ninherits = \"base\"\n\n[[profile.ci.overrides]]\nfilter = \"all()\"\nretries = 1\n";
    let findings = named(&[(NEXTEST, config)], false)?;
    assert!(!findings.iter().any(|finding| {
        finding.starts_with(
            ".config/nextest.toml: profile.base.overrides filter = \"all()\" retries = 3",
        )
    }), "{findings:?}");
    Ok(())
}

#[test]
fn inherited_flaky_policy_with_ci_retries_requires_new_helper_floor() -> TestResult {
    let config = "[profile.default]\nflaky-result = \"fail\"\n\n[profile.ci]\nretries = 2\n";
    let findings = named(&[(NEXTEST, config)], false)?;
    assert!(findings.iter().any(|finding| {
        finding.starts_with(
            ".config/nextest.toml: profile.ci retries = 2 flaky-result = \"fail\"",
        )
    }), "{findings:?}");
    for (version, refused) in [("0.1.125", true), ("0.1.126", false)] {
        let mut repo = view(&["Cargo.toml"], None)?;
        pin_helper(&mut repo, version)?;
        let path = crate::facts::path(NEXTEST)?;
        repo.tracked_paths.insert(path.clone());
        repo.files.insert(path, config.as_bytes().to_vec());
        let error = workflow(&repo).err().map(|error| format!("{error:?}"));
        assert_eq!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("NextestWeakeningHelperTooOld")),
            refused,
            "{version}: {error:?}"
        );
    }
    Ok(())
}
