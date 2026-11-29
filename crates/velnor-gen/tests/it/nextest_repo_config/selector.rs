// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
use super::*;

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

pub(super) fn filter_is_other_package(selector: &str) -> bool {
    if OTHER_PACKAGE_FILTERS.contains(&selector) {
        return true;
    }
    let Some((package, rest)) = selector
        .strip_prefix("package(=")
        .and_then(|remainder| remainder.split_once(") and binary(="))
    else {
        return false;
    };
    let Some((binary, test_path)) = rest.split_once(") and test(=") else {
        return false;
    };
    let Some(test_path) = test_path.strip_suffix(')') else {
        return false;
    };
    let identifier = |value: &str| {
        !value.is_empty()
            && value.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
            })
    };
    package != "velnor-ci"
        && identifier(package)
        && identifier(binary)
        && test_path.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_')
        })
}

pub(super) fn valid_fallback_config(config: &toml::Table) -> bool {
    approved_timeout_inventory(config)
        && valid_integration_config(config)
        && EFFECTIVE_PROFILES.iter().all(|profile| {
            let Ok(entries) = profile_overrides(config, profile) else {
                return false;
            };
            let fallbacks: Vec<_> = entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| filter(entry) == VELNOR_CI_FALLBACK)
                .collect();
            let [(fallback_index, fallback)] = fallbacks.as_slice() else {
                return false;
            };
            has_keys(fallback, &["filter", "slow-timeout"])
                && valid_timeout(fallback, Some("2s"), Some(1))
                && entries.iter().enumerate().all(|(index, entry)| {
                    entry.get("slow-timeout").is_none()
                        || index == *fallback_index
                        || filter_is_other_package(filter(entry))
                        || (*profile == "slow"
                            && filter(entry) == SLOW_PROFILE_FILTER
                            && valid_timeout(entry, Some("400s"), Some(1)))
                        || (index < *fallback_index
                            && filter(entry) == INTEGRATION_FILTER
                            && valid_timeout(entry, Some("30s"), Some(1)))
                        || (index < *fallback_index
                            && applicable_timeouts(config, profile).is_some_and(|expected| {
                                expected
                                    .iter()
                                    .any(|row| row.starts_with(&format!("{}\t", filter(entry))))
                            })
                            && valid_timeout(entry, None, None))
                })
        })
}

pub(super) fn fallback_contract_acceptance() -> TestResult {
    let base = fs::read_to_string(Path::new(ROOT).join(".config/nextest.toml"))?;
    let parsed: toml::Table = toml::from_str(&base)?;
    assert!(
        approved_timeout_inventory(&parsed),
        "the effective timeout inventory changed"
    );
    assert!(
        valid_fallback_config(&parsed),
        "the fallback is not last and unconditional in each effective profile"
    );
    let disjoint_filter = "package(=velnor-gen) and binary(=it) and test(=drift::each_generated_header_names_its_own_config)";
    let timeout =
        toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?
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
    for filter in [
        format!("{disjoint_filter} | all()"),
        format!("{disjoint_filter} or all()"),
        "package(=velnor-ci) and binary(=it) and test(=audit::migration::nextest_discovery_compiles_first_and_executes_the_tests_once)".to_owned(),
    ] {
        let mut candidate = parsed.clone();
        assert!(insert_override_before_fallback(
            &mut candidate,
            &filter,
            timeout.clone()
        ));
        assert!(!approved_timeout_inventory(&candidate), "accepted {filter}");
    }
    let missing_termination = base.replace(
        "slow-timeout = { period = \"2s\", terminate-after = 1 }",
        "slow-timeout = \"2s\"",
    );
    assert!(!valid_fallback_config(&toml::from_str(
        &missing_termination
    )?));
    let fallback_filter = format!("filter = \"{VELNOR_CI_FALLBACK}\"\nslow-timeout");
    let conditional = base.replace(
        &fallback_filter,
        &format!(
            "filter = \"{VELNOR_CI_FALLBACK}\"\nplatform = 'cfg(target_os = \"linux\")'\nslow-timeout"
        ),
    );
    assert!(!valid_fallback_config(&toml::from_str(&conditional)?));
    let behavior_change = base.replace(
        "slow-timeout = { period = \"2s\", terminate-after = 1 }",
        "slow-timeout = { period = \"2s\", terminate-after = 1, on-timeout = \"pass\" }",
    );
    assert!(!valid_fallback_config(&toml::from_str(&behavior_change)?));
    let mut bad_platform = parsed.clone();
    let entry = bad_platform
        .get_mut("profile")
        .and_then(|profiles| profiles.get_mut("default"))
        .and_then(|profile| profile.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .and_then(|entries| {
            entries.iter_mut().find(|entry| {
                entry
                    .as_table()
                    .is_some_and(|entry| filter(entry).contains("plan_generator_check"))
            })
        })
        .and_then(toml::Value::as_table_mut)
        .ok_or("missing scoped timeout")?;
    entry.insert(
        "platform".into(),
        toml::from_str::<toml::Table>("target = 'cfg(target_os = \"linux\")'")
            .map(toml::Value::Table)?,
    );
    assert!(!valid_fallback_config(&bad_platform));
    for filter in [
        "package(=velnor-ci) and not (test(=audit::x))",
        "package(=velnor-ci) and test(::)",
        "package(=velnor-ci) and (test(a) or test(e) or test(i) or test(o) or test(u))",
        "package(=velnor-ci) and test(audit::) | test(/.*/)",
        "package(=velnor-ci) and test(audit::) or test(/.*/)",
        "package(=velnor-ci) and (test(/^io::/) or test(/^tests_run::/) or test(/^tools_local::/) or test(/^escape::/) or test(/^report_caches::/))",
        "package(=velnor-gen) and test(audit::) + all()",
        "package(=velnor-gen) and test(/[(]/) | package(=velnor-ci) | test(/[)]/)",
        "package(=velnor-gen) and binary(/[(]/) | package(=velnor-ci) | binary(/[)]/)",
        "package(=velnor-gen) and test( /[(]/ ) | package(=velnor-ci) | test( /[)]/ )",
        "package(=velnor-gen) and test(audit::) or!test(/a^/)",
    ] {
        let mut candidate = parsed.clone();
        let timeout = toml::from_str::<toml::Table>(
            "slow-timeout = { period = \"30s\", terminate-after = 1 }",
        )?
        .remove("slow-timeout")
        .ok_or("missing slow-timeout")?;
        assert!(insert_override_before_fallback(
            &mut candidate,
            filter,
            timeout
        ));
        assert!(!valid_fallback_config(&candidate), "accepted {filter}");
    }
    let mut changed = parsed.clone();
    let timeout = toml::from_str::<toml::Table>(
        "slow-timeout = { period = \"30s\", terminate-after = 1, on-timeout = \"pass\" }",
    )?
    .remove("slow-timeout")
    .ok_or("missing timeout")?;
    assert!(insert_override_before_fallback(
        &mut changed,
        "package(=velnor-ci) and test(audit::)",
        timeout
    ));
    assert!(!valid_fallback_config(&changed));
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
pub(super) fn integration_contract_acceptance() -> TestResult {
    let mut config: toml::Table = toml::from_str(&fs::read_to_string(
        Path::new(ROOT).join(".config/nextest.toml"),
    )?)?;
    assert!(valid_integration_config(&config));
    remove_integration_candidate(&mut config);
    let base = toml::to_string(&config)?;
    for (platform, period, termination, expected) in [
        (INTEGRATION_PLATFORM, "30s", 1, true),
        ("cfg(target_os = \"linux\")", "30s", 1, false),
        (INTEGRATION_PLATFORM, "31s", 1, false),
        (INTEGRATION_PLATFORM, "30s", 2, false),
    ] {
        let mut candidate: toml::Table = toml::from_str(&base)?;
        let timeout = toml::from_str::<toml::Table>(&format!(
            "slow-timeout = {{ period = \"{period}\", terminate-after = {termination} }}"
        ))?
        .remove("slow-timeout")
        .ok_or("missing timeout")?;
        assert!(insert_integration_candidate(
            &mut candidate,
            INTEGRATION_FILTER,
            platform,
            timeout
        ));
        assert_eq!(valid_integration_config(&candidate), expected);
        if expected {
            assert!(valid_fallback_config(&candidate));
        }
    }
    let spaced = format!(
        "filter = 'package(=velnor-ci) and  binary(=it)'\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}\n"
    );
    let mut spaced_config: toml::Table = toml::from_str(&base)?;
    let mut spaced_entry = toml::from_str::<toml::Table>(&spaced)?;
    let spaced_filter = filter(&spaced_entry).to_owned();
    let timeout = spaced_entry
        .remove("slow-timeout")
        .ok_or("missing timeout")?;
    assert!(insert_integration_candidate(
        &mut spaced_config,
        &spaced_filter,
        INTEGRATION_PLATFORM,
        timeout
    ));
    assert!(!valid_integration_config(&spaced_config));
    let mut ci_only: toml::Table = toml::from_str(&base)?;
    ci_only.get_mut("profile").and_then(|p| p.get_mut("ci")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).ok_or("missing ci overrides")?.push(toml::Value::Table(toml::from_str::<toml::Table>(&format!("filter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}"))?));
    assert!(!valid_integration_config(&ci_only));
    let mut slow_only: toml::Table = toml::from_str(&base)?;
    slow_only.get_mut("profile").and_then(|p| p.get_mut("slow")).and_then(|p| p.get_mut("overrides")).and_then(toml::Value::as_array_mut).ok_or("missing slow overrides")?.push(toml::Value::Table(toml::from_str::<toml::Table>(&format!("filter = \"{INTEGRATION_FILTER}\"\nplatform = '{INTEGRATION_PLATFORM}'\nslow-timeout = {{ period = \"30s\", terminate-after = 1 }}"))?));
    assert!(!valid_integration_config(&slow_only));
    for timeout in [
        "period = \"30s\", terminate-after = 1, on-timeout = \"pass\"",
        "period = \"30s\", terminate-after = 1, unknown = true",
    ] {
        let mut candidate: toml::Table = toml::from_str(&base)?;
        let value = toml::from_str::<toml::Table>(&format!("slow-timeout = {{ {timeout} }}"))?
            .remove("slow-timeout")
            .ok_or("missing timeout")?;
        assert!(insert_integration_candidate(
            &mut candidate,
            INTEGRATION_FILTER,
            INTEGRATION_PLATFORM,
            value
        ));
        assert!(
            !valid_integration_config(&candidate),
            "accepted timeout {timeout}"
        );
    }
    let mut extra_key: toml::Table = toml::from_str(&base)?;
    let timeout =
        toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?
            .remove("slow-timeout")
            .ok_or("missing timeout")?;
    assert!(insert_integration_candidate(
        &mut extra_key,
        INTEGRATION_FILTER,
        INTEGRATION_PLATFORM,
        timeout
    ));
    let mut bad_platform = extra_key.clone();
    let bad_entry = bad_platform
        .get_mut("profile")
        .and_then(|p| p.get_mut("default"))
        .and_then(|p| p.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .and_then(|entries| {
            entries.iter_mut().find(|entry| {
                entry
                    .as_table()
                    .is_some_and(|entry| filter(entry) == INTEGRATION_FILTER)
            })
        })
        .and_then(toml::Value::as_table_mut)
        .ok_or("missing integration entry")?;
    bad_entry.insert("platform".into(), toml::Value::Integer(1));
    assert!(!valid_integration_config(&bad_platform));
    let entry = extra_key
        .get_mut("profile")
        .and_then(|p| p.get_mut("default"))
        .and_then(|p| p.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .and_then(|entries| {
            entries.iter_mut().find(|entry| {
                entry
                    .as_table()
                    .is_some_and(|entry| filter(entry) == INTEGRATION_FILTER)
            })
        })
        .and_then(toml::Value::as_table_mut)
        .ok_or("missing integration entry")?;
    entry.insert(
        "test-group".into(),
        toml::Value::String("unexpected".into()),
    );
    assert!(!valid_integration_config(&extra_key));
    let mut after_fallback: toml::Table = toml::from_str(&base)?;
    let timeout =
        toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?
            .remove("slow-timeout")
            .ok_or("missing timeout")?;
    let mut after_entry = toml::Table::new();
    after_entry.insert(
        "filter".into(),
        toml::Value::String(INTEGRATION_FILTER.into()),
    );
    after_entry.insert(
        "platform".into(),
        toml::Value::String(INTEGRATION_PLATFORM.into()),
    );
    after_entry.insert("slow-timeout".into(), timeout);
    after_fallback
        .get_mut("profile")
        .and_then(|p| p.get_mut("default"))
        .and_then(|p| p.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .ok_or("missing default overrides")?
        .push(toml::Value::Table(after_entry));
    assert!(!valid_integration_config(&after_fallback));
    let mut early: toml::Table = toml::from_str(&base)?;
    let timeout =
        toml::from_str::<toml::Table>("slow-timeout = { period = \"30s\", terminate-after = 1 }")?
            .remove("slow-timeout")
            .ok_or("missing timeout")?;
    let mut early_entry = toml::Table::new();
    early_entry.insert(
        "filter".into(),
        toml::Value::String(INTEGRATION_FILTER.into()),
    );
    early_entry.insert(
        "platform".into(),
        toml::Value::String(INTEGRATION_PLATFORM.into()),
    );
    early_entry.insert("slow-timeout".into(), timeout);
    let early_index = early
        .get("profile")
        .and_then(|p| p.get("default"))
        .and_then(|p| p.get("overrides"))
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
        .and_then(|p| p.get_mut("default"))
        .and_then(|p| p.get_mut("overrides"))
        .and_then(toml::Value::as_array_mut)
        .ok_or("missing default overrides")?
        .insert(early_index, toml::Value::Table(early_entry));
    assert!(!valid_integration_config(&early));
    Ok(())
}
