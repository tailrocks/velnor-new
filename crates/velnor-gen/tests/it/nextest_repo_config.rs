// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
use crate::facts::TestResult;
use std::fs;
use std::path::Path;
const PROFILES: [&str; 2] = ["default", "ci"];
const SERIAL_GROUP: &str = "velnor-ci-serial";
const PLAN_MAIN_GROUPS_ATOM: &str = "test(plan_main_groups::)";
const VELNOR_CI: &str = "package(=velnor-ci)";
const VELNOR_CI_FALLBACK: &str = "package(=velnor-ci) or package(=velnor-gen) or package(=velnor-model) or package(=velnor-release) or package(=velnor-render) or package(=velnor-rust)";
const INTEGRATION_FILTER: &str = "package(=velnor-ci) and binary(=it)";
const INTEGRATION_PLATFORM: &str = "cfg(all(target_os = \"macos\", target_arch = \"aarch64\"))";
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
fn overrides(profile: &str) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(Path::new(ROOT).join(".config/nextest.toml"))?;
    overrides_in(&toml::from_str(&text)?, profile)
}
fn profile_overrides(
    config: &toml::Table,
    profile: &str,
) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    if config
        .get("profile")
        .and_then(|profiles| profiles.get(profile))
        .and_then(toml::Value::as_table)
        .is_none_or(|profile| profile.contains_key("inherits"))
    {
        return Err("missing profile or unsupported profile inheritance".into());
    }
    let mut entries = overrides_in(config, profile)?;
    if profile != "default" {
        entries.extend(overrides_in(config, "default")?);
    }
    Ok(entries)
}
#[rustfmt::skip]
fn remove_integration_candidate(config: &mut toml::Table) {
    if let Some(entries) = config.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut) {
        entries.retain(|entry| entry.as_table().is_none_or(|entry| filter(entry) != INTEGRATION_FILTER));
    }
}
#[rustfmt::skip]
fn insert_override_before_fallback(config: &mut toml::Table, selector: &str, timeout: toml::Value) -> bool {
    let Some(entries) = config
        .get_mut("profile")
        .and_then(|profiles| profiles.get_mut("default"))
        .and_then(|profile| profile.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
    else {
        return false;
    };
    let Some(index) = entries.iter().position(|e| e.as_table().is_some_and(|e| filter(e) == VELNOR_CI_FALLBACK)) else {
        return false;
    };
    let mut entry = toml::Table::new();
    entry.insert("filter".into(), toml::Value::String(selector.to_owned())); entry.insert("slow-timeout".into(), timeout);
    entries.insert(index, toml::Value::Table(entry));
    true
}
fn overrides_in(
    config: &toml::Table,
    profile: &str,
) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    let list = config
        .get("profile")
        .and_then(|p| p.get(profile))
        .and_then(|p| p.get("overrides"))
        .and_then(toml::Value::as_array)
        .ok_or("the profile has no overrides")?;
    Ok(list
        .iter()
        .filter_map(|entry| entry.as_table().cloned())
        .collect())
}
#[rustfmt::skip]
fn filter(e: &toml::Table) -> &str { e.get("filter").and_then(toml::Value::as_str).unwrap_or("") }
fn tests_of(file: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let path = Path::new(ROOT).join("crates/velnor-ci/tests/it").join(file);
    let text = fs::read_to_string(path)?;
    let module = file.trim_end_matches(".rs");
    Ok(text
        .lines()
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|pair| pair[0].trim() == "#[test]")
        .filter_map(|pair| pair[1].strip_prefix("fn ")?.split('(').next())
        .map(|name| format!("{module}::{name}"))
        .collect())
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
            selection.contains(PLAN_MAIN_GROUPS_ATOM)
                && !selection.contains("not ")
                && !selection.contains('!'),
            "profile {profile}: the {SERIAL_GROUP} filter must select {PLAN_MAIN_GROUPS_ATOM} without negation"
        );
    }
    Ok(())
}
#[rustfmt::skip]
const SCOPED_NAMED_TESTS: [&str; 13] = [
    "configuration_targets::configuration_targets_rejects_incomplete_workspace_metadata_before_checks", "configuration_targets::configuration_targets_reports_unknown_when_feature_contexts_are_ambiguous",
    "configuration_targets::contexts::configuration_targets_scopes_hazardous_edges_to_transitive_dependencies", "configuration_targets::contexts::configuration_targets_uses_global_uncertainty_for_unbounded_graphs",
    "run::run_keeps_each_stream_and_every_byte_and_appends_one_record_per_command", "io_target_case::checkout_under_a_cargo_ancestor_still_saves_its_default_target",
    "audit::build_directory::a_build_command_naming_a_build_directory_is_refused", "audit::groups::a_real_grouped_build_passes_the_audit",
    "audit::groups::a_real_grouped_build_passes_the_audit_through_a_symlinked_root", "audit::per_root::a_per_root_audit_compares_only_the_lock_lines_of_its_own_packages",
    "plan_diff::a_check_id_outside_the_identifier_alphabet_is_refused", "plan_main::a_push_reads_the_base_lock_while_it_fits_and_selects_everything_past_the_byte_budget",
    "io_plan_groups::plan_outputs_one_run_or_skip_per_group_and_root",
];
#[rustfmt::skip]
fn exact(name: &str) -> String { format!("test(={name})") }
fn split_top_level<'a>(text: &'a str, word: &str, pipe: bool) -> Option<Vec<&'a str>> {
    let (mut parts, mut depth, mut start) = (Vec::new(), 0, 0);
    for (offset, ch) in text.char_indices() {
        if ch == '(' {
            depth += 1;
        }
        if ch == ')' {
            depth -= 1;
        }
        if depth < 0 {
            return None;
        }
        if depth != 0 {
            continue;
        }
        let rest = &text[offset..];
        let before = text[..offset].chars().next_back();
        let after = rest.get(word.len()..).and_then(|s| s.chars().next());
        let split_word = rest.starts_with(word)
            && before.is_some_and(|ch| ch.is_whitespace() || ch == ')')
            && after.is_some_and(|ch| ch.is_whitespace() || ch == '(');
        if split_word || (pipe && matches!(ch, '|' | '+')) {
            parts.push(text[start..offset].trim());
            start = offset
                + if split_word {
                    word.len()
                } else {
                    ch.len_utf8()
                };
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push(text[start..].trim());
    parts.iter().all(|part| !part.is_empty()).then_some(parts)
}
#[rustfmt::skip]
fn wrapped(text: &str) -> Option<&str> { Some(text.strip_prefix('(')?.strip_suffix(')')?.trim()) }
fn selector_body<'a>(text: &'a str, selector: &str) -> Option<&'a str> {
    text.strip_prefix(selector)?
        .strip_prefix('(')?
        .strip_suffix(')')
}
#[rustfmt::skip]
fn safe_name(text: &str, extra: &str) -> bool { !text.is_empty() && text.chars().any(|ch| ch.is_ascii_alphanumeric()) && text.chars().all(|ch| ch.is_ascii_alphanumeric() || extra.contains(ch)) }
#[rustfmt::skip]
const KNOWN_TESTS: [&str; 32] = ["audit::", "audit::bounds::", "audit::build_script_source::", "cache::", "crates_mirror", "delta_baseline::", "io_inputs_batch::", "io_report::target_identity::", "io_report::wrapped::", "io_restore_cargo::", "io_restore_cargo_dirs::", "io_restore_cold_cargo::", "io_scope_cache::", "io_scope_cache_paths::", "io_scope_cache_races::", "io_raw_paths::", "io_cold_targets::", "io_shared_targets::", "io_foreign_targets::", "io_restored_targets::", "io_nested_targets::", "io_snapshot_storage::", "io_inputs_scope::", "io_inputs_spec::", "prepare::", "plan_main_groups::", "plan_reads_each_roots_sources_to_decide_the_doctest_and_documentation_steps", "run_returns_when_the_command_exits_although_a_background_process_keeps_its_pipes_open", "run_waits_for_all_open_pipes_within_one_shared_grace_period", "run_withholds_counts_when_a_descendant_keeps_the_summary_pipe_open", "run_writes_no_counts_when_a_held_pipe_never_printed_a_summary", "saving_lane_outputs_fit_the_required_context_bound"];
#[rustfmt::skip]
fn safe_test_selector(text: &str) -> bool {
    let Some(body) = selector_body(text, "test") else { return false; };
    body.strip_prefix('=').is_some_and(|name| safe_name(name, "_:") && name.contains("::"))
        || KNOWN_TESTS.contains(&body)
        || body.strip_prefix("/^").and_then(|name| name.strip_suffix("::/"))
            .is_some_and(|name| safe_name(name, "_:"))
}
fn safe_test_group(text: &str, negative: bool, binary: bool) -> bool {
    let text = (!negative)
        .then_some(text)
        .or_else(|| text.strip_prefix("not "));
    text.and_then(wrapped)
        .and_then(|inner| split_top_level(inner, "or", true))
        .is_some_and(|selectors| {
            selectors.iter().all(|s| {
                safe_test_selector(s)
                    || (binary
                        && selector_body(s, "test").is_some_and(|name| safe_name(name, "_:/=~^")))
                    || (binary
                        && selector_body(s, "binary")
                            .and_then(|body| body.strip_prefix('='))
                            .is_some_and(|name| safe_name(name, "_:-")))
            })
        })
}
fn positive_scope(term: &str) -> bool {
    safe_test_selector(term)
        || selector_body(term, "binary") == Some("=it")
        || safe_test_group(term, false, false)
}
fn filter_scopes_velnor_ci(text: &str) -> bool {
    let Some(terms) = text
        .strip_prefix(VELNOR_CI)
        .and_then(|s| s.strip_prefix(" and "))
        .and_then(|s| split_top_level(s, "and", false))
    else {
        return false;
    };
    terms.iter().any(|term| positive_scope(term))
        && terms
            .iter()
            .all(|term| positive_scope(term) || safe_test_group(term, true, false))
}
fn other_package_scope(term: &str) -> bool {
    safe_test_selector(term)
        || selector_body(term, "test").is_some_and(|name| safe_name(name, "_:/=~^"))
        || selector_body(term, "binary")
            .and_then(|body| body.strip_prefix('='))
            .is_some_and(|name| safe_name(name, "_:-"))
        || safe_test_group(term, false, true)
}
fn filter_is_other_package(text: &str) -> bool {
    split_top_level(text, "or", true).is_some_and(|parts| {
        parts.iter().all(|part| {
            let Some((name, rest)) = part
                .strip_prefix("package(=")
                .and_then(|s| s.split_once(')'))
            else {
                return false;
            };
            safe_name(name, "_-")
                && name != "velnor-ci"
                && (rest.is_empty()
                    || rest
                        .strip_prefix(" and ")
                        .and_then(|s| split_top_level(s, "and", false))
                        .is_some_and(|terms| terms.iter().all(|term| other_package_scope(term))))
        })
    })
}
type SlowTimeout = (String, String, Option<i64>);
fn slow_timeout(entry: &toml::Table) -> Option<SlowTimeout> {
    let timeout = entry.get("slow-timeout")?;
    let period = timeout
        .as_str()
        .or_else(|| timeout.get("period")?.as_str())?
        .to_owned();
    let terminate_after = timeout
        .get("terminate-after")
        .and_then(toml::Value::as_integer);
    Some((filter(entry).to_owned(), period, terminate_after))
}
#[rustfmt::skip]
fn has_keys(table: &toml::Table, keys: &[&str]) -> bool { table.len() == keys.len() && keys.iter().all(|key| table.contains_key(*key)) }
#[rustfmt::skip]
fn valid_timeout(entry: &toml::Table, period: Option<&str>, termination: Option<i64>) -> bool {
    entry.get("slow-timeout").and_then(toml::Value::as_table).is_some_and(|timeout| has_keys(timeout, &["period", "terminate-after"]) && period.is_none_or(|p| timeout.get("period").and_then(toml::Value::as_str) == Some(p)) && termination.is_none_or(|n| timeout.get("terminate-after").and_then(toml::Value::as_integer) == Some(n)))
}
#[rustfmt::skip]
fn slow_timeouts(profile: &str) -> Result<Vec<SlowTimeout>, Box<dyn std::error::Error>> {
    let mut entries = overrides(profile)?;
    if profile != "default" {
        entries.extend(overrides("default")?);
    }
    Ok(entries.iter().filter_map(slow_timeout).collect())
}
#[rustfmt::skip]
fn valid_integration_config(config: &toml::Table) -> bool {
    if overrides_in(config, "ci").is_ok_and(|entries| entries.iter().any(|e| filter(e).contains(VELNOR_CI) && filter(e).contains("binary"))) { return false; }
    PROFILES
        .iter()
        .map(|p| profile_overrides(config, p))
        .collect::<Result<Vec<_>, _>>()
        .is_ok_and(|entries| {
            entries.into_iter().all(|entries| {
                let integration: Vec<_> = entries.iter().filter(|e| filter(e).contains(VELNOR_CI) && filter(e).contains("binary")).collect();
                integration.is_empty() || (integration.len() == 1 && has_keys(integration[0], &["filter", "platform", "slow-timeout"]) && filter(integration[0]) == INTEGRATION_FILTER && {
                    let e = integration[0];
                    e.get("platform").and_then(toml::Value::as_str) == Some(INTEGRATION_PLATFORM)
                        && valid_timeout(e, Some("30s"), Some(1))
                })
            })
        })
}
fn assert_tier(tier: &str, atoms: &[String]) -> TestResult {
    for profile in PROFILES {
        let timeouts = slow_timeouts(profile)?;
        for atom in atoms {
            let periods: Vec<&str> = timeouts
                .iter()
                .filter(|timeout| timeout.0.contains(atom))
                .map(|timeout| timeout.1.as_str())
                .collect();
            assert!(
                !periods.is_empty() && periods.iter().all(|period| *period == tier),
                "profile {profile}: {atom} carries {periods:?}, not only {tier}"
            );
        }
    }
    Ok(())
}
#[test]
fn the_named_slow_velnor_ci_tests_keep_the_thirty_second_tier_main_gives_them() -> TestResult {
    let mut atoms: Vec<String> = SCOPED_NAMED_TESTS.iter().map(|name| exact(name)).collect();
    atoms.push(PLAN_MAIN_GROUPS_ATOM.to_owned());
    assert_tier("30s", &atoms)
}
#[rustfmt::skip]
fn valid_fallback_config(config: &toml::Table) -> bool {
    PROFILES.iter().all(|profile| {
        let Ok(entries) = profile_overrides(config, profile) else { return false; };
        let fallbacks: Vec<_> = entries.iter().enumerate().filter(|(_, e)| filter(e) == VELNOR_CI_FALLBACK).collect();
        let [(fallback_index, fallback)] = fallbacks.as_slice() else { return false; };
        has_keys(fallback, &["filter", "slow-timeout"]) && valid_timeout(fallback, Some("2s"), Some(1))
            && entries.iter().enumerate().all(|(i, e)| e.get("slow-timeout").is_none() || i == *fallback_index || filter_is_other_package(filter(e)) || (i < *fallback_index && filter_scopes_velnor_ci(filter(e)) && valid_timeout(e, None, None)))
    })
}
#[test]
#[rustfmt::skip]
fn a_velnor_ci_test_without_a_scoped_tier_keeps_the_two_second_default() -> TestResult {
    let base = fs::read_to_string(Path::new(ROOT).join(".config/nextest.toml"))?;
    let parsed: toml::Table = toml::from_str(&base)?;
    for profile in PROFILES { let entries = profile_overrides(&parsed, profile)?; let fallback = entries.iter().position(|e| filter(e) == VELNOR_CI_FALLBACK).ok_or("missing fallback")?; for (i, e) in entries.iter().enumerate().filter(|(_, e)| e.get("slow-timeout").is_some() && filter(e).contains(VELNOR_CI) && filter(e) != VELNOR_CI_FALLBACK) { assert!(i < fallback && filter_scopes_velnor_ci(filter(e)), "profile {profile}: unrecognized Velnor CI timeout selector: {}", filter(e)); } }
    assert!(valid_fallback_config(&parsed));
    let missing_termination = base.replace("slow-timeout = { period = \"2s\", terminate-after = 1 }", "slow-timeout = \"2s\"");
    assert!(!valid_fallback_config(&toml::from_str(&missing_termination)?));
    let fallback_filter = format!("filter = \"{VELNOR_CI_FALLBACK}\"\nslow-timeout");
    let conditional = base.replace(&fallback_filter, &format!("filter = \"{VELNOR_CI_FALLBACK}\"\nplatform = 'cfg(target_os = \"linux\")'\nslow-timeout"));
    assert!(!valid_fallback_config(&toml::from_str(&conditional)?));
    let behavior_change = base.replace("slow-timeout = { period = \"2s\", terminate-after = 1 }", "slow-timeout = { period = \"2s\", terminate-after = 1, on-timeout = \"pass\" }");
    assert!(!valid_fallback_config(&toml::from_str(&behavior_change)?));
    for filter in ["package(=velnor-ci) and not (test(=audit::x))", "package(=velnor-ci) and test(::)", "package(=velnor-ci) and (test(a) or test(e) or test(i) or test(o) or test(u))", "package(=velnor-ci) and test(audit::) | test(/.*/)", "package(=velnor-ci) and test(audit::) or test(/.*/)", "package(=velnor-gen) and test(audit::) + all()"] {
        let mut candidate = parsed.clone(); let timeout = toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?.remove("slow-timeout").ok_or("missing slow-timeout")?;
        assert!(insert_override_before_fallback(&mut candidate, filter, timeout));
        assert!(!valid_fallback_config(&candidate), "accepted {filter}");
    }
    let mut changed = parsed.clone(); let timeout = toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1, on-timeout = \"pass\" }")?.remove("slow-timeout").ok_or("missing timeout")?;
    assert!(insert_override_before_fallback(&mut changed, "package(=velnor-ci) and test(audit::)", timeout)); assert!(!valid_fallback_config(&changed));
    let mut inherited = parsed.clone();
    inherited
        .get_mut("profile")
        .and_then(|profiles| profiles.get_mut("ci"))
        .and_then(toml::Value::as_table_mut)
        .ok_or("the ci profile is missing")?
        .insert("inherits".into(), toml::Value::String("broad".into()));
    assert!(!valid_fallback_config(&inherited));
    Ok(())
}
#[test]
#[rustfmt::skip]
fn the_macos_arm64_integration_tier_keeps_its_platform_and_deadline() -> TestResult {
    let mut config: toml::Table = toml::from_str(&fs::read_to_string(Path::new(ROOT).join(".config/nextest.toml"))?)?;
    assert!(valid_integration_config(&config));
    remove_integration_candidate(&mut config); let base = toml::to_string(&config)?;
    for (platform, period, termination, expected) in [(INTEGRATION_PLATFORM, "30s", 1, true), ("cfg(target_os = \"linux\")", "30s", 1, false), (INTEGRATION_PLATFORM, "31s", 1, false), (INTEGRATION_PLATFORM, "30s", 2, false)] {
        let candidate = format!(
            "{base}\n[[profile.default.overrides]]\nfilter = \"{INTEGRATION_FILTER}\"\nplatform = '{platform}'\nslow-timeout = {{ period = \"{period}\", terminate-after = {termination} }}\n"
        );
        assert_eq!(valid_integration_config(&toml::from_str(&candidate)?), expected);
    }
    let spaced = format!("{base}\n[[profile.default.overrides]]\nfilter = 'package(=velnor-ci) and  binary(=it)'\nplatform = 'cfg(target_os = \"linux\")'\nslow-timeout = {{ period = \"31s\", terminate-after = 2 }}\n");
    assert!(!valid_integration_config(&toml::from_str(&spaced)?));
    let ci_only = format!("{base}\n[[profile.ci.overrides]]\nfilter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}\n"); assert!(!valid_integration_config(&toml::from_str(&ci_only)?));
    for timeout in ["period = \"30s\", terminate-after = 1, on-timeout = \"pass\"", "period = \"30s\", terminate-after = 1, unknown = true"] {
        let candidate = format!("{base}\n[[profile.default.overrides]]\nfilter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ {timeout} }}\n"); assert!(!valid_integration_config(&toml::from_str(&candidate)?), "accepted timeout {timeout}");
    }
    let extra_key = format!("{base}\n[[profile.default.overrides]]\nfilter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}\ntest-group = 'unexpected'\n"); assert!(!valid_integration_config(&toml::from_str(&extra_key)?));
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
        &[
            "plan_diff::every_recorded_case_matches_the_legacy_op",
            "resolve_qualification::every_recorded_case_matches_the_legacy_op",
            "io_plan_docs::plan_treats_sources_over_the_total_size_bound_as_possibly_holding_docs",
        ]
        .iter()
        .map(|name| exact(name))
        .collect::<Vec<_>>(),
    )
}
