// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use crate::facts::TestResult;

const PROFILES: [&str; 2] = ["default", "ci"];
const SERIAL_GROUP: &str = "velnor-ci-serial";
const PLAN_MAIN_GROUPS_ATOM: &str = "test(plan_main_groups::)";
const VELNOR_CI: &str = "package(=velnor-ci)";
const VELNOR_CI_FALLBACK: &str = "package(=velnor-ci) or package(=velnor-gen) or package(=velnor-model) or package(=velnor-release) or package(=velnor-render) or package(=velnor-rust)";
const INTEGRATION_FILTER: &str = "package(=velnor-ci) and binary(=it)";
const INTEGRATION_PLATFORM: &str = "cfg(all(target_os = \"macos\", target_arch = \"aarch64\"))";

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn overrides(profile: &str) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(root().join(".config/nextest.toml"))?;
    let config: toml::Table = toml::from_str(&text)?;
    let list = config
        .get("profile")
        .and_then(|profiles| profiles.get(profile))
        .and_then(|profile| profile.get("overrides"))
        .and_then(toml::Value::as_array)
        .ok_or("the profile has no overrides")?;
    Ok(list
        .iter()
        .filter_map(|entry| entry.as_table().cloned())
        .collect())
}

fn filter(entry: &toml::Table) -> &str {
    entry
        .get("filter")
        .and_then(toml::Value::as_str)
        .unwrap_or("")
}

fn tests_of(file: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let path = root().join("crates/velnor-ci/tests/it").join(file);
    let text = fs::read_to_string(path)?;
    let module = file.trim_end_matches(".rs");
    let mut names = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if line.trim() == "#[test]" {
            let declared = lines.next().unwrap_or("");
            if let Some(name) = declared
                .strip_prefix("fn ")
                .and_then(|rest| rest.split('(').next())
            {
                names.push(format!("{module}::{name}"));
            }
        }
    }
    Ok(names)
}

#[test]
fn the_velnor_ci_serial_group_holds_every_plan_main_groups_test() -> TestResult {
    let names = tests_of("plan_main_groups.rs")?;
    assert!(names.len() >= 6, "{names:?}");
    for profile in PROFILES {
        let grouped: Vec<toml::Table> = overrides(profile)?
            .into_iter()
            .filter(|entry| {
                entry.get("test-group").and_then(toml::Value::as_str) == Some(SERIAL_GROUP)
            })
            .collect();
        assert_eq!(grouped.len(), 1, "profile {profile}");
        let selection = filter(&grouped[0]);
        assert!(
            selection.contains(PLAN_MAIN_GROUPS_ATOM),
            "profile {profile}: {PLAN_MAIN_GROUPS_ATOM} is missing from the {SERIAL_GROUP} filter"
        );
        assert!(
            !selection.contains("not ") && !selection.contains('!'),
            "profile {profile}: the {SERIAL_GROUP} filter negates"
        );
    }
    Ok(())
}

const SCOPED_NAMED_TESTS: [&str; 13] = [
    "configuration_targets::configuration_targets_rejects_incomplete_workspace_metadata_before_checks",
    "configuration_targets::configuration_targets_reports_unknown_when_feature_contexts_are_ambiguous",
    "configuration_targets::contexts::configuration_targets_scopes_hazardous_edges_to_transitive_dependencies",
    "configuration_targets::contexts::configuration_targets_uses_global_uncertainty_for_unbounded_graphs",
    "run::run_keeps_each_stream_and_every_byte_and_appends_one_record_per_command",
    "io_target_case::checkout_under_a_cargo_ancestor_still_saves_its_default_target",
    "audit::build_directory::a_build_command_naming_a_build_directory_is_refused",
    "audit::groups::a_real_grouped_build_passes_the_audit",
    "audit::groups::a_real_grouped_build_passes_the_audit_through_a_symlinked_root",
    "audit::per_root::a_per_root_audit_compares_only_the_lock_lines_of_its_own_packages",
    "plan_diff::a_check_id_outside_the_identifier_alphabet_is_refused",
    "plan_main::a_push_reads_the_base_lock_while_it_fits_and_selects_everything_past_the_byte_budget",
    "io_plan_groups::plan_outputs_one_run_or_skip_per_group_and_root",
];

fn exact(name: &str) -> String {
    format!("test(={name})")
}

fn split_top_level<'a>(text: &'a str, word: &str, pipe: bool) -> Option<Vec<&'a str>> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    let mut offset = 0;
    while offset < text.len() {
        let rest = &text[offset..];
        let ch = rest.chars().next()?;
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ => {}
        }
        if depth == 0 {
            let has_word = rest.starts_with(word)
                && offset > 0
                && text[..offset]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace)
                && rest[word.len()..]
                    .chars()
                    .next()
                    .is_some_and(char::is_whitespace);
            let has_pipe = pipe && ch == '|';
            if has_word || has_pipe {
                parts.push(text[start..offset].trim());
                offset += if has_word { word.len() } else { ch.len_utf8() };
                start = offset;
                continue;
            }
        }
        offset += ch.len_utf8();
    }
    if depth != 0 {
        return None;
    }
    parts.push(text[start..].trim());
    parts.iter().all(|part| !part.is_empty()).then_some(parts)
}

fn wrapped(text: &str) -> Option<&str> {
    let inner = text.strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0;
    for (offset, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 && offset + ch.len_utf8() != text.len() {
            return None;
        }
    }
    Some(inner.trim())
}

fn selector_body<'a>(text: &'a str, selector: &str) -> Option<&'a str> {
    text.strip_prefix(selector)?
        .strip_prefix('(')?
        .strip_suffix(')')
}

fn safe_identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | ':'))
}

fn safe_package_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
}

fn safe_test_selector(text: &str) -> bool {
    let Some(body) = selector_body(text, "test") else {
        return false;
    };
    if let Some(exact) = body.strip_prefix('=') {
        return safe_identifier(exact);
    }
    if let Some(prefix) = body.strip_prefix('~') {
        return safe_identifier(prefix);
    }
    if let Some(regex) = body
        .strip_prefix('/')
        .and_then(|body| body.strip_suffix('/'))
    {
        return regex.strip_prefix('^').is_some_and(safe_identifier);
    }
    safe_identifier(body)
}

fn safe_test_group(text: &str) -> bool {
    test_group_selectors(text).is_some()
}

fn test_group_selectors(text: &str) -> Option<Vec<&str>> {
    let selectors = split_top_level(wrapped(text)?, "or", true)?;
    selectors
        .iter()
        .all(|selector| safe_test_selector(selector))
        .then_some(selectors)
}

fn safe_negative_test_group(text: &str) -> bool {
    text.strip_prefix("not ")
        .and_then(wrapped)
        .is_some_and(|inner| {
            split_top_level(inner, "or", true).is_some_and(|selectors| {
                selectors
                    .iter()
                    .all(|selector| safe_test_selector(selector))
            })
        })
}

fn filter_scopes_velnor_ci(text: &str) -> bool {
    let Some(rest) = text
        .strip_prefix(VELNOR_CI)
        .and_then(|text| text.strip_prefix(" and "))
    else {
        return false;
    };
    let Some(terms) = split_top_level(rest, "and", false) else {
        return false;
    };
    let mut has_scope = false;
    for term in terms {
        if safe_test_selector(term)
            || selector_body(term, "binary") == Some("=it")
            || safe_test_group(term)
        {
            has_scope = true;
        } else if !safe_negative_test_group(term) {
            return false;
        }
    }
    has_scope
}

fn filter_is_other_package(text: &str) -> bool {
    let Some(package) = text.strip_prefix("package(=") else {
        return false;
    };
    let Some(end) = package.find(')') else {
        return false;
    };
    let name = &package[..end];
    let rest = &package[end + 1..];
    safe_package_name(name)
        && name != "velnor-ci"
        && (rest.is_empty() || rest.starts_with(" and "))
        && split_top_level(text, "or", true).is_some_and(|parts| parts.len() == 1)
}

fn test_selectors(text: &str) -> Vec<&str> {
    let Some(rest) = text
        .strip_prefix(VELNOR_CI)
        .and_then(|text| text.strip_prefix(" and "))
    else {
        return Vec::new();
    };
    let Some(terms) = split_top_level(rest, "and", false) else {
        return Vec::new();
    };
    let mut selectors = Vec::new();
    for term in terms {
        if safe_test_selector(term) {
            selectors.push(term);
        } else if let Some(group) = test_group_selectors(term) {
            selectors.extend(group);
        }
    }
    selectors
}

struct SlowTimeout {
    filter: String,
    period: String,
    terminate_after: Option<i64>,
    platform: Option<toml::Value>,
}

fn slow_timeout(entry: &toml::Table) -> Option<SlowTimeout> {
    let timeout = entry.get("slow-timeout")?;
    let period = match timeout {
        toml::Value::String(period) => period.clone(),
        _ => timeout.get("period")?.as_str()?.to_owned(),
    };
    Some(SlowTimeout {
        filter: filter(entry).to_owned(),
        period,
        terminate_after: timeout
            .get("terminate-after")
            .and_then(toml::Value::as_integer),
        platform: entry.get("platform").cloned(),
    })
}

fn slow_timeouts(profile: &str) -> Result<Vec<SlowTimeout>, Box<dyn std::error::Error>> {
    let mut chain = overrides(profile)?;
    if profile != "default" {
        chain.extend(overrides("default")?);
    }
    Ok(chain.iter().filter_map(slow_timeout).collect())
}

fn assert_tier(tier: &str, atoms: &[String]) -> TestResult {
    for profile in PROFILES {
        let timeouts = slow_timeouts(profile)?;
        for atom in atoms {
            let periods: Vec<&str> = timeouts
                .iter()
                .filter(|timeout| test_selectors(&timeout.filter).contains(&atom.as_str()))
                .map(|timeout| timeout.period.as_str())
                .collect();
            assert!(
                !periods.is_empty() && periods.iter().all(|period| *period == tier),
                "profile {profile}: {atom} carries {periods:?}, not only {tier}"
            );
        }
    }
    Ok(())
}

fn exact_atoms(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| exact(name)).collect()
}

#[test]
fn the_named_slow_velnor_ci_tests_keep_the_thirty_second_tier_main_gives_them() -> TestResult {
    let mut atoms = exact_atoms(&SCOPED_NAMED_TESTS);
    atoms.push(PLAN_MAIN_GROUPS_ATOM.to_owned());
    assert_tier("30s", &atoms)
}

#[test]
fn a_velnor_ci_test_without_a_scoped_tier_keeps_the_two_second_default() -> TestResult {
    for profile in PROFILES {
        let timeouts = slow_timeouts(profile)?;
        let fallback: Vec<usize> = timeouts
            .iter()
            .enumerate()
            .filter(|(_, timeout)| timeout.filter == VELNOR_CI_FALLBACK)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(
            fallback.len(),
            1,
            "profile {profile}: the exact repository fallback must occur once"
        );
        let fallback_index = fallback[0];
        let fallback_timeout = &timeouts[fallback_index];
        assert_eq!(fallback_timeout.period, "2s", "profile {profile}");
        for (index, timeout) in timeouts.iter().enumerate() {
            if index == fallback_index {
                continue;
            }
            if filter_is_other_package(&timeout.filter) {
                continue;
            }
            assert!(
                filter_scopes_velnor_ci(&timeout.filter),
                "profile {profile}: timeout filter {:?} can match Velnor CI without a positive test or binary selector",
                timeout.filter
            );
            assert!(
                index < fallback_index,
                "profile {profile}: no Velnor CI timeout may follow the package-wide fallback"
            );
        }
    }
    Ok(())
}

fn valid_integration_timeout(timeout: &SlowTimeout) -> bool {
    timeout.filter == INTEGRATION_FILTER
        && timeout.platform.as_ref().and_then(toml::Value::as_str) == Some(INTEGRATION_PLATFORM)
        && timeout.period == "30s"
        && timeout.terminate_after == Some(1)
}

#[test]
fn the_macos_arm64_integration_tier_keeps_its_platform_and_deadline() -> TestResult {
    let timeout = SlowTimeout {
        filter: INTEGRATION_FILTER.to_owned(),
        period: "30s".to_owned(),
        terminate_after: Some(1),
        platform: Some(toml::Value::String(INTEGRATION_PLATFORM.to_owned())),
    };
    assert!(valid_integration_timeout(&timeout));

    let mut changed = SlowTimeout {
        filter: timeout.filter.clone(),
        period: timeout.period.clone(),
        terminate_after: timeout.terminate_after,
        platform: Some(toml::Value::String("cfg(target_os = \"linux\")".to_owned())),
    };
    assert!(!valid_integration_timeout(&changed));
    changed.platform = timeout.platform.clone();
    changed.period = "31s".to_owned();
    assert!(!valid_integration_timeout(&changed));
    changed.period = timeout.period.clone();
    changed.terminate_after = Some(2);
    assert!(!valid_integration_timeout(&changed));

    for profile in PROFILES {
        for entry in overrides(profile)? {
            if filter(&entry) == INTEGRATION_FILTER {
                let configured = slow_timeout(&entry)
                    .ok_or("the integration timeout entry is missing its timeout")?;
                assert!(valid_integration_timeout(&configured), "profile {profile}");
            }
        }
    }
    Ok(())
}

#[test]
fn the_measured_slow_velnor_ci_families_get_the_thirty_second_tier() -> TestResult {
    assert_tier(
        "30s",
        &[
            "test(/^delta_freshness::/)".to_owned(),
            "test(/^plan_git::/)".to_owned(),
            "test(/^io_report::/)".to_owned(),
            exact(
                "mise_version_plan::a_change_to_mise_version_runs_the_velnor_gen_tests_that_read_it",
            ),
        ],
    )
}

#[test]
fn the_replays_of_every_recorded_case_get_the_sixty_second_tier() -> TestResult {
    assert_tier(
        "60s",
        &exact_atoms(&[
            "plan_diff::every_recorded_case_matches_the_legacy_op",
            "resolve_qualification::every_recorded_case_matches_the_legacy_op",
            "io_plan_docs::plan_treats_sources_over_the_total_size_bound_as_possibly_holding_docs",
        ]),
    )
}
