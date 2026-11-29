// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
use crate::facts::TestResult;
use std::fs;
use std::path::Path;
const PROFILES: [&str; 2] = ["default", "ci"];
const EFFECTIVE_PROFILES: [&str; 3] = ["default", "ci", "slow"];
const APPROVED_DEFAULT_TIMEOUTS: &str = r"
package(=velnor-ci) and test(/^plan_generator_check::/)	-	120s	3	-
package(=velnor-ci) and (test(io_restore_cargo::) | test(io_restore_cargo_dirs::) | test(io_restore_cold_cargo::) | test(io_raw_paths::) | test(io_cold_targets::) | test(io_shared_targets::) | test(io_foreign_targets::) | test(io_restored_targets::) | test(io_nested_targets::) | test(io_snapshot_storage::) | test(io_inputs_scope::) | test(io_inputs_batch::) | test(io_inputs_spec::) | test(io_scope_cache::) | test(io_scope_cache_races::) | test(io_scope_cache_paths::)) and not (test(=io_scope_cache::changed_checkout_inputs_or_identity_refuse_scope_reuse) | test(=io_scope_cache::malformed_or_missing_scope_caches_refuse_save_and_remove_the_old_snapshot))	-	30s	1	-
package(=velnor-ci) and (test(=audit::migration::targets::a_cross_target_created_by_cargo_at_the_source_root_does_not_hide_source_changes) | test(=audit::migration::nextest_discovery_compiles_first_and_executes_the_tests_once) | test(=audit::stale_run::an_input_changed_after_its_run_names_the_input_and_the_stale_unit))	-	30s	1	-
package(=velnor-ci) and test(audit::build_script_source::)	-	30s	4	-
package(=velnor-ci) and test(crates_mirror)	-	30s	4	success-output,threads-required
package(=velnor-ci) and test(plan_reads_each_roots_sources_to_decide_the_doctest_and_documentation_steps)	-	30s	4	-
package(=velnor-ci) and test(delta_baseline::)	-	30s	1	-
package(=velnor-ci) and test(audit::bounds::)	-	30s	4	-
package(=velnor-ci) and (test(=io_scope_cache::changed_checkout_inputs_or_identity_refuse_scope_reuse) | test(=io_scope_cache::malformed_or_missing_scope_caches_refuse_save_and_remove_the_old_snapshot))	-	60s	1	-
package(=velnor-ci) and (test(=audit::freshness::distinct_declared_trees_cannot_exceed_the_audit_scan_budget) | test(=audit::freshness::repeated_directory_declarations_share_the_audit_scan_budget) | test(=audit::inventory::directly_named_files_do_not_consume_the_directory_walk_budget) | test(=release_manifests::an_excluded_example_and_a_nested_workspace_are_not_packages_of_the_root))	-	30s	1	-
package(=velnor-ci) and test(=cache_prune_fresh::a_pruned_build_directory_leaves_every_dependency_fresh_for_the_next_build)	-	30s	1	-
package(=velnor-ci) and (test(run_returns_when_the_command_exits_although_a_background_process_keeps_its_pipes_open) | test(run_waits_for_all_open_pipes_within_one_shared_grace_period) | test(run_withholds_counts_when_a_descendant_keeps_the_summary_pipe_open) | test(run_writes_no_counts_when_a_held_pipe_never_printed_a_summary))	-	30s	1	-
package(=velnor-ci) and (test(/^audit::real_includes::/) | test(=docs_only_plan::a_docs_only_change_plans_by_the_helper_the_pin_names))	-	60s	5	-
package(=velnor-ci) and (test(=audit::build_directory::a_build_command_naming_a_build_directory_is_refused) | test(=audit::groups::a_real_grouped_build_passes_the_audit) | test(=audit::groups::a_real_grouped_build_passes_the_audit_through_a_symlinked_root) | test(=audit::per_root::a_per_root_audit_compares_only_the_lock_lines_of_its_own_packages) | test(=plan_diff::a_check_id_outside_the_identifier_alphabet_is_refused) | test(=plan_main::a_push_reads_the_base_lock_while_it_fits_and_selects_everything_past_the_byte_budget) | test(=io_plan_groups::plan_outputs_one_run_or_skip_per_group_and_root) | test(plan_main_groups::))	-	30s	1	-
package(=velnor-ci) and (test(=plan_diff::every_recorded_case_matches_the_legacy_op) | test(=resolve_qualification::every_recorded_case_matches_the_legacy_op) | test(=io_plan_docs::plan_treats_sources_over_the_total_size_bound_as_possibly_holding_docs))	-	60s	1	-
package(=velnor-ci) and test(audit::)	-	30s	2	-
package(=velnor-ci) and (test(/^io_scope_cache::/) | test(/^io_scope_cache_paths::/) | test(/^io_scope_cache_races::/) | test(/^io_plan_docs::/) | test(/^delta::/) | test(/^delta_freshness::/) | test(/^delta_integrity::/) | test(/^delta_metadata::/) | test(/^delta_tree::/) | test(/^delta_availability::/) | test(/^delta_registry_fingerprints::/) | test(/^delta_scoped_fingerprints::/) | test(/^delta_source::/) | test(/^delta_binding::/) | test(/^delta_cap::/) | test(/^delta_target_paths::/) | test(/^prepare::/) | test(/^prepare_compat::/) | test(/^resolve_qualification::/) | test(/^resolve_run::/) | test(/^io_inputs_batch::/) | test(/^io_inputs_spec::/) | test(/^io_inputs_scope::/) | test(=run::run_exits_with_the_exit_code_of_the_command) | test(/^run_capture::/) | test(/^run_archives::/) | test(/^run_env::/) | test(/^run_evidence::/) | test(/^run_escape::/) | test(/^run_nextest::/) | test(/^run_nextest_early_bound::/) | test(/^run_nextest_early_escape::/) | test(/^run_nextest_extract::/) | test(/^run_nextest_reconcile::/) | test(/^run_summary::/) | test(/^io_restore::/) | test(/^io_restore_cargo::/) | test(/^io_restore_cold_cargo::/) | test(/^io_restore_links::/) | test(/^io_restore_symlinks::/) | test(/^io_restored_targets::/) | test(/^io_shared_targets::/) | test(/^io_foreign_targets::/) | test(/^io_nested_targets::/) | test(/^io_cold_targets::/) | test(/^io_snapshot_storage::/) | test(/^io_report::/) | test(/^io_plan::/) | test(/^io_plan_forged::/) | test(/^io_plan_groups::/) | test(/^io_plan_lint::/) | test(/^io_plan_policy::/) | test(/^cache_credential_scrub::/) | test(/^cache_credential_scrub_tokens::/) | test(/^cache_flow::/) | test(/^cache_budget::/) | test(/^plan_diff::/) | test(/^plan_diff_paths::/) | test(/^plan_git::/) | test(/^plan_main::/) | test(/^fetch_reports::/) | test(/^fetch_server::/) | test(/^fetch_real_cargo::/) | test(/^mbx_out_dirs::/) | test(/^base_expiry::/) | test(/^check_metadata_gen::/) | test(/^sources_fetch::/) | test(/^plan_api::/) | test(/^fetch_git_home::/) | test(/^cache::/) | test(/^cache_credential_scrub_hardening::/) | test(/^cache_credential_scrub_crates::/) | test(/^prepare_components::/) | test(/^prepare_lock_key::/) | test(/^prepare_inputs::/) | test(/^check_configurations::/) | test(/^cache_safety::/) | test(/^io_cold::/) | test(/^artifact_stage::/) | test(/^artifact_stage_paths::/) | test(/^io_report_slowest::/) | test(/^sparse_checkout_state::/) | test(/^fetch::/) | test(/^io_raw_paths::/) | test(/^run_nextest_output::/))	-	30s	1	-
package(=velnor-ci) and (test(=run::run_keeps_each_stream_and_every_byte_and_appends_one_record_per_command) | test(=io_target_case::checkout_under_a_cargo_ancestor_still_saves_its_default_target))	-	30s	1	-
package(=velnor-ci) and test(=mise_version_plan::a_change_to_mise_version_runs_the_velnor_gen_tests_that_read_it)	-	30s	1	-
package(=velnor-ci) and (test(=configuration_targets::configuration_targets_rejects_incomplete_workspace_metadata_before_checks) | test(=configuration_targets::configuration_targets_reports_unknown_when_feature_contexts_are_ambiguous) | test(=configuration_targets::contexts::configuration_targets_scopes_hazardous_edges_to_transitive_dependencies) | test(=configuration_targets::contexts::configuration_targets_uses_global_uncertainty_for_unbounded_graphs))	-	30s	1	-
package(=velnor-ci) and test(=cache_credential_scrub_cargo::a_restored_git_database_without_hooks_fetch_head_or_logs_still_serves_real_cargo)	-	30s	1	-
package(=velnor-ci) and test(=io::early_list_dir::tests::the_real_probe_is_not_defeated_by_processes_spawned_concurrently)	-	30s	1	-
package(=velnor-ci) or package(=velnor-gen) or package(=velnor-model) or package(=velnor-release) or package(=velnor-render) or package(=velnor-rust)	-	2s	1	-
";
const APPROVED_CI_TIMEOUTS: &str = r"
package(=velnor-ci) and test(/^plan_generator_check::/)	-	120s	3	-
package(=velnor-ci) and (test(=audit::migration::targets::a_cross_target_created_by_cargo_at_the_source_root_does_not_hide_source_changes) | test(=audit::migration::nextest_discovery_compiles_first_and_executes_the_tests_once) | test(=audit::stale_run::an_input_changed_after_its_run_names_the_input_and_the_stale_unit))	-	30s	1	-
package(=velnor-ci) and test(audit::build_script_source::)	-	30s	4	-
package(=velnor-ci) and test(crates_mirror)	-	30s	4	priority,success-output,threads-required
package(=velnor-ci) and test(plan_reads_each_roots_sources_to_decide_the_doctest_and_documentation_steps)	-	30s	4	-
package(=velnor-ci) and test(delta_baseline::)	-	30s	1	-
package(=velnor-ci) and test(audit::bounds::)	-	30s	4	-
package(=velnor-ci) and (test(=io_scope_cache::changed_checkout_inputs_or_identity_refuse_scope_reuse) | test(=io_scope_cache::malformed_or_missing_scope_caches_refuse_save_and_remove_the_old_snapshot))	-	60s	1	-
package(=velnor-ci) and (test(=audit::freshness::distinct_declared_trees_cannot_exceed_the_audit_scan_budget) | test(=audit::freshness::repeated_directory_declarations_share_the_audit_scan_budget) | test(=audit::inventory::directly_named_files_do_not_consume_the_directory_walk_budget) | test(=release_manifests::an_excluded_example_and_a_nested_workspace_are_not_packages_of_the_root))	-	30s	1	-
package(=velnor-ci) and test(=cache_prune_fresh::a_pruned_build_directory_leaves_every_dependency_fresh_for_the_next_build)	-	30s	1	-
package(=velnor-ci) and test(=cache_credential_scrub_cargo::a_restored_git_database_without_hooks_fetch_head_or_logs_still_serves_real_cargo)	-	30s	1	-
package(=velnor-ci) and (test(run_returns_when_the_command_exits_although_a_background_process_keeps_its_pipes_open) | test(run_waits_for_all_open_pipes_within_one_shared_grace_period) | test(run_withholds_counts_when_a_descendant_keeps_the_summary_pipe_open) | test(run_writes_no_counts_when_a_held_pipe_never_printed_a_summary))	-	30s	1	-
package(=velnor-ci) and (test(/^audit::real_includes::/) | test(=docs_only_plan::a_docs_only_change_plans_by_the_helper_the_pin_names))	-	60s	5	-
package(=velnor-ci) and (test(=audit::build_directory::a_build_command_naming_a_build_directory_is_refused) | test(=audit::groups::a_real_grouped_build_passes_the_audit) | test(=audit::groups::a_real_grouped_build_passes_the_audit_through_a_symlinked_root) | test(=audit::per_root::a_per_root_audit_compares_only_the_lock_lines_of_its_own_packages) | test(=plan_diff::a_check_id_outside_the_identifier_alphabet_is_refused) | test(=plan_main::a_push_reads_the_base_lock_while_it_fits_and_selects_everything_past_the_byte_budget) | test(=io_plan_groups::plan_outputs_one_run_or_skip_per_group_and_root) | test(plan_main_groups::))	-	30s	1	-
package(=velnor-ci) and (test(=plan_diff::every_recorded_case_matches_the_legacy_op) | test(=resolve_qualification::every_recorded_case_matches_the_legacy_op) | test(=io_plan_docs::plan_treats_sources_over_the_total_size_bound_as_possibly_holding_docs))	-	60s	1	-
package(=velnor-ci) and test(audit::)	-	30s	2	-
package(=velnor-ci) and (test(/^io_scope_cache::/) | test(/^io_scope_cache_paths::/) | test(/^io_scope_cache_races::/) | test(/^io_plan_docs::/) | test(/^delta::/) | test(/^delta_freshness::/) | test(/^delta_integrity::/) | test(/^delta_metadata::/) | test(/^delta_tree::/) | test(/^delta_availability::/) | test(/^delta_registry_fingerprints::/) | test(/^delta_scoped_fingerprints::/) | test(/^delta_source::/) | test(/^delta_binding::/) | test(/^delta_cap::/) | test(/^delta_target_paths::/) | test(/^prepare::/) | test(/^prepare_compat::/) | test(/^resolve_qualification::/) | test(/^resolve_run::/) | test(/^io_inputs_batch::/) | test(/^io_inputs_spec::/) | test(/^io_inputs_scope::/) | test(=run::run_exits_with_the_exit_code_of_the_command) | test(/^run_capture::/) | test(/^run_archives::/) | test(/^run_env::/) | test(/^run_evidence::/) | test(/^run_escape::/) | test(/^run_nextest::/) | test(/^run_nextest_early_bound::/) | test(/^run_nextest_early_escape::/) | test(/^run_nextest_extract::/) | test(/^run_nextest_reconcile::/) | test(/^run_summary::/) | test(/^io_restore::/) | test(/^io_restore_cargo::/) | test(/^io_restore_cold_cargo::/) | test(/^io_restore_links::/) | test(/^io_restore_symlinks::/) | test(/^io_restored_targets::/) | test(/^io_shared_targets::/) | test(/^io_foreign_targets::/) | test(/^io_nested_targets::/) | test(/^io_cold_targets::/) | test(/^io_snapshot_storage::/) | test(/^io_report::/) | test(/^io_plan::/) | test(/^io_plan_forged::/) | test(/^io_plan_groups::/) | test(/^io_plan_lint::/) | test(/^io_plan_policy::/) | test(/^cache_credential_scrub::/) | test(/^cache_credential_scrub_tokens::/) | test(/^cache_flow::/) | test(/^cache_budget::/) | test(/^plan_diff::/) | test(/^plan_diff_paths::/) | test(/^plan_git::/) | test(/^plan_main::/) | test(/^fetch_reports::/) | test(/^fetch_server::/) | test(/^fetch_real_cargo::/) | test(/^mbx_out_dirs::/) | test(/^base_expiry::/) | test(/^check_metadata_gen::/) | test(/^sources_fetch::/) | test(/^plan_api::/) | test(/^fetch_git_home::/) | test(/^cache::/) | test(/^cache_credential_scrub_hardening::/) | test(/^cache_credential_scrub_crates::/) | test(/^prepare_components::/) | test(/^prepare_lock_key::/) | test(/^prepare_inputs::/) | test(/^check_configurations::/) | test(/^cache_safety::/) | test(/^io_cold::/) | test(/^artifact_stage::/) | test(/^artifact_stage_paths::/) | test(/^io_report_slowest::/) | test(/^sparse_checkout_state::/) | test(/^fetch::/) | test(/^io_raw_paths::/) | test(/^run_nextest_output::/))	-	30s	1	-
package(=velnor-ci) and (test(=run::run_keeps_each_stream_and_every_byte_and_appends_one_record_per_command) | test(=io_target_case::checkout_under_a_cargo_ancestor_still_saves_its_default_target))	-	30s	1	-
package(=velnor-ci) and test(=mise_version_plan::a_change_to_mise_version_runs_the_velnor_gen_tests_that_read_it)	-	30s	1	-
package(=velnor-ci) and (test(=configuration_targets::configuration_targets_rejects_incomplete_workspace_metadata_before_checks) | test(=configuration_targets::configuration_targets_reports_unknown_when_feature_contexts_are_ambiguous) | test(=configuration_targets::contexts::configuration_targets_scopes_hazardous_edges_to_transitive_dependencies) | test(=configuration_targets::contexts::configuration_targets_uses_global_uncertainty_for_unbounded_graphs))	-	30s	1	-
";
const APPROVED_SLOW_TIMEOUTS: &str = r"
test(=audit::bounds::limit_env::a_tree_above_100000_entries_passes_under_the_default_limit)	-	400s	1	-
";
const SERIAL_GROUP: &str = "velnor-ci-serial";
const PLAN_MAIN_GROUPS_ATOM: &str = "test(plan_main_groups::)";
const VELNOR_CI_FALLBACK: &str = "package(=velnor-ci) or package(=velnor-gen) or package(=velnor-model) or package(=velnor-release) or package(=velnor-render) or package(=velnor-rust)";
const INTEGRATION_FILTER: &str = "package(=velnor-ci) and binary(=it)";
const INTEGRATION_PLATFORM: &str = "cfg(all(target_os = \"macos\", target_arch = \"aarch64\"))";
const SLOW_PROFILE_FILTER: &str =
    "test(=audit::bounds::limit_env::a_tree_above_100000_entries_passes_under_the_default_limit)";
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
fn overrides(profile: &str) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(Path::new(ROOT).join(".config/nextest.toml"))?;
    overrides_in(&toml::from_str(&text)?, profile)
}
#[rustfmt::skip]
fn profile_overrides(config: &toml::Table, profile: &str) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    if config.get("profile").and_then(|profiles| profiles.get(profile)).and_then(toml::Value::as_table).is_none_or(|profile| profile.contains_key("inherits")) { return Err("missing profile or unsupported profile inheritance".into()); }
    let mut entries = overrides_in(config, profile)?; if profile != "default" { entries.extend(overrides_in(config, "default")?); } Ok(entries)
}
fn applicable_timeouts(config: &toml::Table, profile: &str) -> Option<Vec<String>> {
    profile_overrides(config, profile)
        .ok()?
        .iter()
        .filter(|entry| {
            entry.get("slow-timeout").is_some()
                && !filter_is_other_package(filter(entry))
                && filter(entry) != INTEGRATION_FILTER
        })
        .map(|entry| {
            if !valid_timeout(entry, None, None) {
                return None;
            }
            let timeout = entry.get("slow-timeout")?;
            let period = timeout.get("period")?.as_str()?;
            let terminate_after = timeout.get("terminate-after")?.as_integer()?;
            if entry.contains_key("platform") {
                return None;
            }
            let other_keys = entry
                .keys()
                .filter(|key| !["filter", "platform", "slow-timeout"].contains(&key.as_str()))
                .cloned()
                .collect::<Vec<_>>()
                .join(",");
            let other_keys = if other_keys.is_empty() {
                "-"
            } else {
                &other_keys
            };
            Some(format!(
                "{}\t{}\t{}\t{}\t{}",
                filter(entry),
                "-",
                period,
                terminate_after,
                other_keys
            ))
        })
        .collect()
}
#[rustfmt::skip]
fn approved_timeout_inventory(config: &toml::Table) -> bool {
    let Some(profiles) = config.get("profile").and_then(toml::Value::as_table) else { return false; };
    if profiles.keys().any(|profile| !EFFECTIVE_PROFILES.contains(&profile.as_str())) || EFFECTIVE_PROFILES.iter().any(|profile| !profiles.contains_key(*profile)) || profiles.get("slow").and_then(|profile| profile.get("default-filter")).and_then(toml::Value::as_str) != Some(SLOW_PROFILE_FILTER) { return false; }
    EFFECTIVE_PROFILES.iter().all(|profile| {
        let Some(entries) = applicable_timeouts(config, profile) else { return false; };
        let expected = match *profile { "default" => APPROVED_DEFAULT_TIMEOUTS.trim_matches('\n').to_owned(), "ci" => format!("{}\n{}", APPROVED_CI_TIMEOUTS.trim_matches('\n'), APPROVED_DEFAULT_TIMEOUTS.trim_matches('\n')), "slow" => format!("{}\n{}", APPROVED_SLOW_TIMEOUTS.trim_matches('\n'), APPROVED_DEFAULT_TIMEOUTS.trim_matches('\n')), _ => return false };
        entries.join("\n") == expected
    })
}
#[rustfmt::skip]
fn remove_integration_candidate(config: &mut toml::Table) {
    if let Some(entries) = config.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut) { entries.retain(|entry| entry.as_table().is_none_or(|entry| filter(entry) != INTEGRATION_FILTER)); }
}
#[rustfmt::skip]
fn insert_override_before_fallback(config: &mut toml::Table, selector: &str, timeout: toml::Value) -> bool {
    let Some(entries) = config.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut) else { return false; };
    let Some(index) = entries.iter().position(|e| e.as_table().is_some_and(|e| filter(e) == VELNOR_CI_FALLBACK)) else { return false; };
    let mut entry = toml::Table::new(); entry.insert("filter".into(), toml::Value::String(selector.to_owned())); entry.insert("slow-timeout".into(), timeout); entries.insert(index, toml::Value::Table(entry)); true
}
#[rustfmt::skip]
fn insert_integration_candidate(config: &mut toml::Table, selector: &str, platform: &str, timeout: toml::Value) -> bool {
    if !insert_override_before_fallback(config, selector, timeout) { return false; }
    let Some(entry) = config.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).and_then(|entries| entries.iter_mut().find(|entry| entry.as_table().is_some_and(|entry| filter(entry) == selector))).and_then(toml::Value::as_table_mut) else { return false; };
    entry.insert("platform".into(), toml::Value::String(platform.to_owned())); true
}
#[rustfmt::skip]
fn overrides_in(config: &toml::Table, profile: &str) -> Result<Vec<toml::Table>, Box<dyn std::error::Error>> {
    let list = config.get("profile").and_then(|p| p.get(profile)).and_then(|p| p.get("overrides")).and_then(toml::Value::as_array).ok_or("the profile has no overrides")?;
    Ok(list.iter().filter_map(|entry| entry.as_table().cloned()).collect())
}
#[rustfmt::skip]
fn filter(e: &toml::Table) -> &str { e.get("filter").and_then(toml::Value::as_str).unwrap_or("") }
fn tests_of(file: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(Path::new(ROOT).join("crates/velnor-ci/tests/it").join(file))?;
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
#[rustfmt::skip]
const OTHER_PACKAGE_FILTERS: [&str; 14] = [
    "package(=velnor-gen) and binary(=it) and (test(/^concurrency::/) | test(=crates_mirror::mirror_is_explicit_scoped_and_precedes_every_job_tools) | test(=declared_command_wrappers::wrappers_cannot_hide_a_repository_script_from_the_write_token_rule) | test(=job_trust_boundary::no_token_or_verdict_step_follows_repository_code_in_the_same_job))",
    "package(=velnor-gen) and binary(=it) and (test(=drift::the_workflows_committed_in_this_repository_are_what_its_own_config_generates) or test(=drift::the_externals_list_of_this_repository_covers_the_generator_closure) or test(=generated_check_repo::a_hand_edited_and_resealed_workflow_makes_velnor_gen_check_exit_one_naming_the_file) or test(=generated_check_repo::an_unsealed_hand_edit_is_refused_and_a_regenerated_workflow_passes_again))",
    "package(=velnor-gen) and binary(=it) and (test(=freshness::generate_rejects_a_build_script_that_is_a_filesystem_symlink) or test(=untracked_config::an_untracked_config_is_refused_by_generate_and_check_and_names_the_file) or test(=no_test_only_flags::no_rendered_workflow_carries_the_test_only_fetch_flags) or test(=tools_anchor_size::a_twenty_one_root_parallel_workflow_with_a_read_per_job_is_refused_and_one_read_renders) or test(=io_identity::a_checkout_without_an_origin_keeps_its_schedule_when_renamed) or test(=io_identity::generate_refuses_a_hand_written_workflow_with_a_forged_marker) or test(=io_identity::generate_still_removes_a_genuinely_generated_stale_workflow) or test(=io_identity::local_origin_generates_when_the_schedule_does_not_need_the_identity) or test(=io_identity::local_origin_is_rejected_when_a_hashed_schedule_needs_the_identity) or test(=io_identity::repository_case_does_not_change_schedule_identity) or test(=io_identity::schedules_use_the_remote_repository_and_transport_independent_identity))",
    "package(=velnor-gen) and binary(=it) and (test(=golden::every_sample_repository_renders_exactly_its_expected_files) or test(=fork_fence_invariant::every_job_of_every_sample_that_a_pull_request_reaches_is_fenced) or test(=trim_job::publication::no_job_of_any_sample_that_can_run_on_a_pull_request_or_merge_group_holds_actions_write) or test(=unused_anchors::no_rendered_sample_workflow_has_an_anchor_nobody_aliases) or test(=token_order::no_job_holds_a_token_after_a_step_that_runs_checkout_code) or test(=repo_sample::the_recorded_repository_sample_has_a_root_per_workspace_with_the_members_cargo_reports) or test(=nested_target_dir::no_root_of_any_sample_builds_inside_a_package_directory_from_the_new_helper) or test(=mbx_compiling_only::every_sample_job_that_installs_tools_sets_the_mbx_cache_dir_at_0_1_112))",
    "package(=velnor-gen) and binary(=it) and (test(=needs_size::cache_context_is_bounded_from_its_producers_without_unrelated_plan_outputs) | test(=helper_perl_environment::trusted_launcher_preserves_helper_arguments_and_failure_status) | test(=helper_perl_environment::trusted_shasum_ignores_perl_startup_and_inherited_launcher_poison) | test(=helper_integrity::rendered_commands_ignore_path_shadows_and_refuse_a_replaced_helper) | test(=helper_startup::trusted_invocations_ignore_bash_env_startup) | test(=helper_startup::trusted_invocations_ignore_imported_exec_functions) | test(=helper_startup::trusted_invocations_ignore_imported_shell_options) | test(=release_yml_raw::provenance_is_written_only_for_a_strict_sidecar) | test(=ruleset::the_help_one_liner_stops_at_the_first_failed_post) | test(=declared_command_wrappers::wrappers_cannot_hide_a_helper_call))",
    "package(=velnor-gen) and binary(=it) and (test(=release_cargo_include::a_cargo_config_include_is_refused_in_every_form_in_a_real_repository) or test(=release_cargo_include::a_cargo_config_key_off_the_harmless_list_is_refused_in_a_real_repository) or test(=release_cargo_include::a_cargo_config_of_harmless_keys_is_accepted_in_a_real_repository) or test(=release_symlink::a_committed_cargo_symlink_hiding_a_credential_provider_is_refused_in_a_real_repository) or test(=release_ruleset_lock_version::the_ruleset_command_refuses_a_lock_version_of_a_released_member) or test(=release_nested_toolchain::a_root_toolchain_taken_from_a_path_is_refused_in_a_real_repository) or test(=golden_env::the_update_switch_leaves_the_expected_files_alone_when_it_is_zero) or test(=golden_env::the_update_switch_rewrites_the_expected_files_when_it_is_one) or test(=golden_env::the_update_switch_leaves_the_ruleset_alone_when_it_is_zero) or test(=golden_env::the_update_switch_rewrites_the_ruleset_when_it_is_one) or test(=cache_mode_default::no_generated_job_leaves_the_cache_mode_to_the_default))",
    "package(=velnor-gen) and binary(=it) and (test(=step_refs_sweep::every_steps_reference_names_a_step_of_its_own_job) or test(=step_refs_sweep::every_steps_reference_in_a_feature_lane_or_test_group_names_a_step_of_its_own_job) or test(=step_refs_sweep::every_steps_reference_in_a_lint_test_setup_or_private_sources_job_names_a_step_of_its_own_job) or test(=step_refs_sweep::every_steps_reference_in_the_release_workflow_names_a_step_of_its_own_job) or test(~step_refs_shapes::) or test(~step_refs_release_shapes::))",
    "package(=velnor-gen) and binary(=it) and test(/^setup_action/)",
    "package(=velnor-gen) and binary(=it) and test(=generator_check::plain::every_regular_rust_file_of_the_repository_that_is_plain_has_no_read)",
    "package(=velnor-gen) and binary(=it) and test(=mise_trust::generate_and_check_run_cargo_metadata_in_an_untrusted_mbx_checkout_without_a_manual_trust)",
    "package(=velnor-gen) and binary(=it) and test(saving_lane_outputs_fit_the_required_context_bound)",
    "package(=velnor-gen) and test(=download_retry::a_release_metadata_download_that_fails_midway_is_retried_without_its_partial_bytes)",
    "package(=velnor-gen) and test(=helper_tool_paths::setup_records_non_default_tools_and_rendered_calls_use_them)",
    "package(=velnor-runner-host)",
];
#[rustfmt::skip]
fn filter_is_other_package(text: &str) -> bool {
    if OTHER_PACKAGE_FILTERS.contains(&text) {
        return true;
    }
    let Some((package, rest)) = text
        .strip_prefix("package(=")
        .and_then(|text| text.split_once(") and binary(="))
    else {
        return false;
    };
    let Some((binary, test)) = rest.split_once(") and test(=") else {
        return false;
    };
    let Some(test) = test.strip_suffix(')') else {
        return false;
    };
    package != "velnor-ci"
        && is_selector_identifier(package)
        && is_selector_identifier(binary)
        && test.split("::").all(is_rust_identifier)
}
fn is_selector_identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}
fn is_rust_identifier(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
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
    let integration_like = |entry: &toml::Table| filter(entry).contains("package(=velnor-ci)") && filter(entry).contains("binary");
    if ["ci", "slow"].iter().any(|profile| overrides_in(config, profile).is_ok_and(|entries| entries.iter().any(integration_like))) { return false; }
    EFFECTIVE_PROFILES.iter().map(|p| profile_overrides(config, p)).collect::<Result<Vec<_>, _>>().is_ok_and(|entries| entries.into_iter().all(|entries| {
        let integration: Vec<_> = entries.iter().enumerate().filter(|(_, e)| integration_like(e)).collect();
        if integration.is_empty() { return true; }
        let [(integration_index, e)] = integration.as_slice() else { return false; };
        let fallback = entries.iter().position(|entry| filter(entry) == VELNOR_CI_FALLBACK);
        let relevant_after_integration = entries.iter().skip(integration_index + 1).filter(|entry| entry.get("slow-timeout").is_some() && !filter_is_other_package(filter(entry))).collect::<Vec<_>>();
        has_keys(e, &["filter", "platform", "slow-timeout"]) && filter(e) == INTEGRATION_FILTER && e.get("platform").and_then(toml::Value::as_str) == Some(INTEGRATION_PLATFORM) && valid_timeout(e, Some("30s"), Some(1)) && fallback.is_some_and(|fallback_index| fallback_index > *integration_index) && relevant_after_integration.len() == 1 && filter(relevant_after_integration[0]) == VELNOR_CI_FALLBACK
    }))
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
    approved_timeout_inventory(config) && valid_integration_config(config) && EFFECTIVE_PROFILES.iter().all(|profile| {
        let Ok(entries) = profile_overrides(config, profile) else { return false; };
        let fallbacks: Vec<_> = entries.iter().enumerate().filter(|(_, e)| filter(e) == VELNOR_CI_FALLBACK).collect();
        let [(fallback_index, fallback)] = fallbacks.as_slice() else { return false; };
        has_keys(fallback, &["filter", "slow-timeout"]) && valid_timeout(fallback, Some("2s"), Some(1))
            && entries.iter().enumerate().all(|(i, e)| e.get("slow-timeout").is_none() || i == *fallback_index || filter_is_other_package(filter(e)) || (*profile == "slow" && filter(e) == SLOW_PROFILE_FILTER && valid_timeout(e, Some("400s"), Some(1))) || (i < *fallback_index && filter(e) == INTEGRATION_FILTER && valid_timeout(e, Some("30s"), Some(1))) || (i < *fallback_index && applicable_timeouts(config, profile).is_some_and(|expected| expected.iter().any(|row| row.starts_with(&format!("{}\t", filter(e))))) && valid_timeout(e, None, None)))
    })
}
#[test]
#[rustfmt::skip]
fn a_velnor_ci_test_without_a_scoped_tier_keeps_the_two_second_default() -> TestResult {
    let base = fs::read_to_string(Path::new(ROOT).join(".config/nextest.toml"))?;
    let parsed: toml::Table = toml::from_str(&base)?;
    assert!(approved_timeout_inventory(&parsed), "the effective timeout inventory changed");
    assert!(valid_fallback_config(&parsed), "the fallback is not last and unconditional in each effective profile");
    let disjoint_filter = "package(=velnor-gen) and binary(=it) and test(=drift::each_generated_header_names_its_own_config)";
    let timeout = toml::from_str::<toml::Table>(
        "slow-timeout = { period = \"30s\", terminate-after = 1 }",
    )?
    .remove("slow-timeout")
    .ok_or("missing timeout")?;
    let mut disjoint = parsed.clone();
    assert!(insert_integration_candidate(
        &mut disjoint,
        disjoint_filter,
        INTEGRATION_PLATFORM,
        timeout.clone()
    ));
    assert!(valid_fallback_config(&disjoint));
    for filter in [format!("{disjoint_filter} | all()"), format!("{disjoint_filter} or all()"), "package(=velnor-ci) and binary(=it) and test(=audit::migration::nextest_discovery_compiles_first_and_executes_the_tests_once)".to_owned()] {
        let mut candidate = parsed.clone();
        assert!(insert_override_before_fallback(
            &mut candidate,
            &filter,
            timeout.clone()
        ));
        assert!(!approved_timeout_inventory(&candidate), "accepted {filter}");
    }
    let missing_termination = base.replace("slow-timeout = { period = \"2s\", terminate-after = 1 }", "slow-timeout = \"2s\"");
    assert!(!valid_fallback_config(&toml::from_str(&missing_termination)?));
    let fallback_filter = format!("filter = \"{VELNOR_CI_FALLBACK}\"\nslow-timeout");
    let conditional = base.replace(&fallback_filter, &format!("filter = \"{VELNOR_CI_FALLBACK}\"\nplatform = 'cfg(target_os = \"linux\")'\nslow-timeout"));
    assert!(!valid_fallback_config(&toml::from_str(&conditional)?));
    let behavior_change = base.replace("slow-timeout = { period = \"2s\", terminate-after = 1 }", "slow-timeout = { period = \"2s\", terminate-after = 1, on-timeout = \"pass\" }");
    assert!(!valid_fallback_config(&toml::from_str(&behavior_change)?));
    let mut bad_platform = parsed.clone(); let entry = bad_platform.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).and_then(|entries| entries.iter_mut().find(|entry| entry.as_table().is_some_and(|entry| filter(entry).contains("plan_generator_check")))).and_then(toml::Value::as_table_mut).ok_or("missing scoped timeout")?;
    entry.insert("platform".into(), toml::from_str::<toml::Table>("target = 'cfg(target_os = \"linux\")'").map(toml::Value::Table)?); assert!(!valid_fallback_config(&bad_platform));
    for filter in ["package(=velnor-ci) and not (test(=audit::x))", "package(=velnor-ci) and test(::)", "package(=velnor-ci) and (test(a) or test(e) or test(i) or test(o) or test(u))", "package(=velnor-ci) and test(audit::) | test(/.*/)", "package(=velnor-ci) and test(audit::) or test(/.*/)", "package(=velnor-ci) and (test(/^io::/) or test(/^tests_run::/) or test(/^tools_local::/) or test(/^escape::/) or test(/^report_caches::/))", "package(=velnor-gen) and test(audit::) + all()", "package(=velnor-gen) and test(/[(]/) | package(=velnor-ci) | test(/[)]/)", "package(=velnor-gen) and binary(/[(]/) | package(=velnor-ci) | binary(/[)]/)", "package(=velnor-gen) and test( /[(]/ ) | package(=velnor-ci) | test( /[)]/ )", "package(=velnor-gen) and test(audit::) or!test(/a^/)"] {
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
        let mut candidate: toml::Table = toml::from_str(&base)?;
        let timeout = toml::from_str::<toml::Table>(&format!("slow-timeout = {{ period = \"{period}\", terminate-after = {termination} }}"))?.remove("slow-timeout").ok_or("missing timeout")?;
        assert!(insert_integration_candidate(&mut candidate, INTEGRATION_FILTER, platform, timeout)); assert_eq!(valid_integration_config(&candidate), expected); if expected { assert!(valid_fallback_config(&candidate)); }
    }
    let spaced = format!("filter = 'package(=velnor-ci) and  binary(=it)'\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}\n");
    let mut spaced_config: toml::Table = toml::from_str(&base)?;
    let mut spaced_entry = toml::from_str::<toml::Table>(&spaced)?; let spaced_filter = filter(&spaced_entry).to_owned(); let timeout = spaced_entry.remove("slow-timeout").ok_or("missing timeout")?;
    assert!(insert_integration_candidate(&mut spaced_config, &spaced_filter, INTEGRATION_PLATFORM, timeout));
    assert!(!valid_integration_config(&spaced_config));
    let mut ci_only: toml::Table = toml::from_str(&base)?;
    ci_only.get_mut("profile").and_then(|p| p.get_mut("ci")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).ok_or("missing ci overrides")?.push(toml::Value::Table(toml::from_str::<toml::Table>(&format!("filter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}"))?)); assert!(!valid_integration_config(&ci_only));
    let mut slow_only: toml::Table = toml::from_str(&base)?;
    slow_only.get_mut("profile").and_then(|p| p.get_mut("slow")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).ok_or("missing slow overrides")?.push(toml::Value::Table(toml::from_str::<toml::Table>(&format!("filter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}"))?)); assert!(!valid_integration_config(&slow_only));
    for timeout in ["period = \"30s\", terminate-after = 1, on-timeout = \"pass\"", "period = \"30s\", terminate-after = 1, unknown = true"] {
        let mut candidate: toml::Table = toml::from_str(&base)?;
        let value = toml::from_str::<toml::Table>(&format!("slow-timeout = {{ {timeout} }}"))?.remove("slow-timeout").ok_or("missing timeout")?;
        assert!(insert_integration_candidate(&mut candidate, INTEGRATION_FILTER, INTEGRATION_PLATFORM, value));
        assert!(!valid_integration_config(&candidate), "accepted timeout {timeout}");
    }
    let mut extra_key: toml::Table = toml::from_str(&base)?;
    let timeout = toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?.remove("slow-timeout").ok_or("missing timeout")?;
    assert!(insert_integration_candidate(&mut extra_key, INTEGRATION_FILTER, INTEGRATION_PLATFORM, timeout));
    let mut bad_platform = extra_key.clone(); let bad_entry = bad_platform.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).and_then(|entries| entries.iter_mut().find(|entry| entry.as_table().is_some_and(|entry| filter(entry) == INTEGRATION_FILTER))).and_then(toml::Value::as_table_mut).ok_or("missing integration entry")?;
    bad_entry.insert("platform".into(), toml::Value::Integer(1)); assert!(!valid_integration_config(&bad_platform));
    let entry = extra_key.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).and_then(|entries| entries.iter_mut().find(|entry| entry.as_table().is_some_and(|entry| filter(entry) == INTEGRATION_FILTER))).and_then(toml::Value::as_table_mut).ok_or("missing integration entry")?;
    entry.insert("test-group".into(), toml::Value::String("unexpected".into()));
    assert!(!valid_integration_config(&extra_key));
    let mut after_fallback: toml::Table = toml::from_str(&base)?;
    let timeout = toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?.remove("slow-timeout").ok_or("missing timeout")?;
    let mut after_entry = toml::Table::new(); after_entry.insert("filter".into(), toml::Value::String(INTEGRATION_FILTER.into())); after_entry.insert("platform".into(), toml::Value::String(INTEGRATION_PLATFORM.into())); after_entry.insert("slow-timeout".into(), timeout);
    after_fallback.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).ok_or("missing default overrides")?.push(toml::Value::Table(after_entry));
    assert!(!valid_integration_config(&after_fallback));
    let mut early: toml::Table = toml::from_str(&base)?;
    let timeout = toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?.remove("slow-timeout").ok_or("missing timeout")?;
    let mut early_entry = toml::Table::new(); early_entry.insert("filter".into(), toml::Value::String(INTEGRATION_FILTER.into())); early_entry.insert("platform".into(), toml::Value::String(INTEGRATION_PLATFORM.into())); early_entry.insert("slow-timeout".into(), timeout);
    let early_index = early.get("profile").and_then(|p| p.get("default")).and_then(|p| p.get("overrides")).and_then(toml::Value::as_array).and_then(|entries| entries.iter().position(|entry| entry.as_table().is_some_and(|entry| filter(entry).contains("plan_generator_check")))).ok_or("missing 120 second tier")?;
    early.get_mut("profile").and_then(|p| p.get_mut("default")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).ok_or("missing default overrides")?.insert(early_index, toml::Value::Table(early_entry));
    assert!(!valid_integration_config(&early));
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
