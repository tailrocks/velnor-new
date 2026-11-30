// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
use crate::facts::TestResult;
use std::fs;
use std::path::Path;
mod selector;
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
package(=velnor-ci) and (test(=cache_prune_fresh::a_pruned_build_directory_leaves_every_dependency_fresh_for_the_next_build) | test(/^cache_prune_fresh::b[i]nary::b[i]nary_check_metadata_remains_fresh$/) | test(/^cache_prune_fresh::b[i]nary::clippy_b[i]nary_metadata_remains_fresh$/) | test(/^cache_prune_fresh::grouped::nested_workspace_records_retain_both_b[i]nary_units$/) | test(/^cache_prune_fresh::negative::unproven_b[i]nary_and_script_units_are_pruned_with_library_controls_fresh$/) | test(=cache_prune_fresh::negative::changed_record_root_cannot_retain_metadata) | test(=cache_prune_fresh::negative::changed_record_argv_cannot_retain_metadata) | test(=cache_prune_fresh::negative::changed_record_environment_cannot_retain_metadata) | test(=cache_prune_fresh::negative::unsupported_launch_cannot_retain_metadata) | test(=cache_prune_fresh::negative::changed_captured_home_config_cannot_retain_metadata) | test(=cache_prune_fresh::dep_info_only::dep_info_without_reported_metadata_does_not_retain_binary_unit) | test(/^cache_prune_fresh::b[i]nary::managed_mirror_named_b[i]nary_metadata_remains_fresh_after_restore$/))	-	30s	1	-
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
package(=velnor-ci) and (test(=cache_prune_fresh::a_pruned_build_directory_leaves_every_dependency_fresh_for_the_next_build) | test(/^cache_prune_fresh::b[i]nary::b[i]nary_check_metadata_remains_fresh$/) | test(/^cache_prune_fresh::b[i]nary::clippy_b[i]nary_metadata_remains_fresh$/) | test(/^cache_prune_fresh::grouped::nested_workspace_records_retain_both_b[i]nary_units$/) | test(/^cache_prune_fresh::negative::unproven_b[i]nary_and_script_units_are_pruned_with_library_controls_fresh$/) | test(=cache_prune_fresh::negative::changed_record_root_cannot_retain_metadata) | test(=cache_prune_fresh::negative::changed_record_argv_cannot_retain_metadata) | test(=cache_prune_fresh::negative::changed_record_environment_cannot_retain_metadata) | test(=cache_prune_fresh::negative::unsupported_launch_cannot_retain_metadata) | test(=cache_prune_fresh::negative::changed_captured_home_config_cannot_retain_metadata) | test(=cache_prune_fresh::dep_info_only::dep_info_without_reported_metadata_does_not_retain_binary_unit) | test(/^cache_prune_fresh::b[i]nary::managed_mirror_named_b[i]nary_metadata_remains_fresh_after_restore$/))	-	30s	1	-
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
                && !selector::filter_is_other_package(filter(entry))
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
fn valid_integration_config(config: &toml::Table) -> bool {
    let integration_like = |entry: &toml::Table| {
        filter(entry).contains("package(=velnor-ci)") && filter(entry).contains("binary")
    };
    if ["ci", "slow"].iter().any(|profile| {
        overrides_in(config, profile).is_ok_and(|entries| entries.iter().any(integration_like))
    }) {
        return false;
    }
    EFFECTIVE_PROFILES
        .iter()
        .map(|profile| profile_overrides(config, profile))
        .collect::<Result<Vec<_>, _>>()
        .is_ok_and(|profiles| {
            profiles.into_iter().all(|entries| {
                let integration: Vec<_> = entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| integration_like(entry))
                    .collect();
                if integration.is_empty() {
                    return true;
                }
                let [(integration_index, entry)] = integration.as_slice() else {
                    return false;
                };
                let fallback = entries
                    .iter()
                    .position(|entry| filter(entry) == VELNOR_CI_FALLBACK);
                let relevant_after_integration: Vec<_> = entries
                    .iter()
                    .skip(integration_index + 1)
                    .filter(|entry| {
                        entry.get("slow-timeout").is_some()
                            && !selector::filter_is_other_package(filter(entry))
                    })
                    .collect();
                has_keys(entry, &["filter", "platform", "slow-timeout"])
                    && filter(entry) == INTEGRATION_FILTER
                    && entry.get("platform").and_then(toml::Value::as_str)
                        == Some(INTEGRATION_PLATFORM)
                    && valid_timeout(entry, Some("30s"), Some(1))
                    && fallback.is_some_and(|fallback_index| fallback_index > *integration_index)
                    && relevant_after_integration.len() == 1
                    && filter(relevant_after_integration[0]) == VELNOR_CI_FALLBACK
            })
        })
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
#[test]
fn a_velnor_ci_test_without_a_scoped_tier_keeps_the_two_second_default() -> TestResult {
    selector::fallback_contract_acceptance()
}
#[test]
fn the_macos_arm64_integration_tier_keeps_its_platform_and_deadline() -> TestResult {
    selector::integration_contract_acceptance()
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
fn assert_integration_order_controls(base: &str) -> TestResult {
    let mut after_fallback: toml::Table = toml::from_str(base)?;
    let timeout =
        toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?
            .remove("slow-timeout")
            .ok_or("missing timeout")?;
    let after_entry = integration_candidate_entry(timeout);
    after_fallback
        .get_mut("profile")
        .and_then(|profiles| profiles.get_mut("default"))
        .and_then(|profile| profile.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .ok_or("missing default overrides")?
        .push(toml::Value::Table(after_entry));
    assert!(!valid_integration_config(&after_fallback));

    let mut early: toml::Table = toml::from_str(base)?;
    let timeout =
        toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?
            .remove("slow-timeout")
            .ok_or("missing timeout")?;
    let entry = integration_candidate_entry(timeout);
    let early_index = early
        .get("profile")
        .and_then(|profiles| profiles.get("default"))
        .and_then(|profile| profile.get("overrides"))
        .and_then(toml::Value::as_array)
        .and_then(|entries| {
            entries.iter().position(|entry| {
                entry
                    .as_table()
                    .is_some_and(|entry| filter(entry).contains("plan_generator_check"))
            })
        })
        .ok_or("missing 120 second tier")?;
    early
        .get_mut("profile")
        .and_then(|profiles| profiles.get_mut("default"))
        .and_then(|profile| profile.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .ok_or("missing default overrides")?
        .insert(early_index, toml::Value::Table(entry));
    assert!(!valid_integration_config(&early));
    Ok(())
}

fn integration_candidate_entry(timeout: toml::Value) -> toml::Table {
    toml::Table::from_iter([
        (
            "filter".into(),
            toml::Value::String(INTEGRATION_FILTER.into()),
        ),
        (
            "platform".into(),
            toml::Value::String(INTEGRATION_PLATFORM.into()),
        ),
        ("slow-timeout".into(), timeout),
    ])
}
