# Testing the generator

| Layer | Proves | Where |
|---|---|---|
| Rule tests | One function: this input gives this output | Next to the code, in each crate |
| Golden tests | A whole sample repository gives exactly the expected files | `crates/velnor-gen/tests/it/golden.rs` |
| Helper tests | `velnor-ci` commands against temporary folders and recorded API responses | `crates/velnor-ci/tests/it/` |
| Real runs | The generated workflow works on GitHub | `velnor-lab` nightly and this repository's CI |

## Rules

- Assert what a user of the generator can observe: the written files, the selection, an error's type and path. Never the wording of a message, the length of a list, or a private structure.
- A test name states the behavior, for example `docs_only_change_selects_nothing`.
- A rule test is a table of inputs and outputs, not one test per case.
- No test starts a program found through `PATH` or touches the network. `.config/nextest.toml` wraps every test binary, when nextest lists it and when it runs it, in `env PATH=/nonexistent`, and `no_programs` fails if `git`, `cargo` or `sh` can still be found through `PATH`. A program named by an absolute path is not blocked by the wrapper, so the rules below say what each program may do.
  - `git` and `cargo` start only in an `io` test module: a file or folder under `crates/velnor-gen/tests/it` named `io` or starting with `io_`. `git` starts through `io_git`. Nothing checks `cargo`.
  - `no_programs::git_scan::only_io_test_modules_start_git` checks git. It parses with `syn` every file the `it` test binary compiles, found the way rustc finds it: from `tests/it/main.rs`, through `mod x;` (`x.rs` or `x/mod.rs`, relative to the right directory), `#[path]` on file and inline modules (with the path base of an inline module) and `include!` with a literal path. Every literal `#[path]` candidate is followed, plain or inside `cfg_attr`, and so is the default file whenever a candidate is conditional.
  - A file that is not an `io` file by its own path fails when it names git: a string (plain, raw, byte or C) equal to `git` or ending in `/git`, a `concat!` that joins to such a string, a call of `git`, or the identifier `io_git` or a string that contains it. Raw identifiers (`r#git`) count as the plain name. A `mod io_*;` declaration alone is fine.
  - The same test fails on a `#[path]` or `include!` argument that is not a string literal (inside `cfg_attr` too), a module with no file, a file that does not parse, a file under `tests/it` that the walk never reaches, and a compiled file outside `tests/it`.
  - It also fails on any macro in a scanned file, a `macro_rules!` definition or a call, whose tokens outside string literals contain `include`, `mod`, or `path`. Only `path` needs a following `=` (the attribute form `path = ..`). The one exception is an inline module, `mod name { .. }`, with no `#[path]`. A variable named `path` in an `assert!` or `format!` passes.
  - The one allowed file outside `tests/it` is the guard: the module `no_programs::git_scan` and the files it loads, all under `crates/velnor-gen/tests/guard`. The test scans them too. They may hold git strings only inside `const` and `static` items. They must name no `Command` or `process` anywhere, `const` and `static` items included.
  - `no_programs::git_scan::the_scan_flags_every_way_to_start_git_and_nothing_else` runs the tables in `crates/velnor-gen/tests/guard/git_cases.rs`, `git_guard_cases.rs` and `git_expansion_cases.rs`: the forms the check must catch and the forms it must leave alone.
  - A shell (`/bin/sh`, `/bin/bash`, or `setup_action::program("sh")` and `program("bash")`) starts only by absolute path, to run a generated `run:` script, a script the repository ships (for example under `qualification/`), or a fixture script of the test such as a stub tool or a watchdog. Nothing checks this.
  - The git check covers the Rust source of the compiled test files. The token rule above catches `include`, `path =`, and a `mod` not followed by a brace.
  - A macro written on purpose to rebuild an attribute or to drop a brace group can still evade the walk, for example `ps! { path "x" mod {} x; }`. The `mod` exemption also accepts a `mod` with no name before the brace. Nothing checks these. Code review is the control for deliberately built macros.
  - It does not expand a macro from another crate or a procedural macro, so what they generate from tokens without those words goes unchecked. For a macro body that does not parse as arguments it searches the text for the strings only, not for a `concat!` join.
  - It does not check git run by a shell command or a script (`/bin/sh -c "/usr/bin/git init"`), or git started in a child process by the `velnor-gen` binary when a non-io test runs it on a repository with a `.git` folder (`crates/velnor-gen/src/io/pin.rs`). Nothing checks these.
  - It does not check program names built on purpose: `["g", "i", "t"].concat()`, `format!`, string concatenation and escapes. Nothing checks these.
  - The `io` modules are tested by the real runs.
- One behavior is tested at one layer.
- A test that drives nextest through `cargo-nextest` (`audit::migration::nextest_discovery_compiles_first_and_executes_the_tests_once` in `velnor-ci`) needs the version `mise.toml` pins in the mise data directory. Run `mise install` in the repository root once. Without it the test fails and names the pin.

### Timeout tiers

Timeouts are set in `.config/nextest.toml` (at the repository root), not in this file. A test is killed after `period` times `terminate-after`. The table lists each override group once, in file order.

| # | Tests | Period | Terminate after | `profile.default` | `profile.ci` |
|---|---|---|---|---|---|
| 0 | velnor-ci: `audit::bounds::limit_env::a_tree_above_100000_entries_passes_under_the_default_limit`. `-P slow` runs it at this period; plain default and `--profile ci` runs skip it through `profile.default.default-filter`. | 400 s | 1 | no | no (the generated lane runs it via `--ignore-default-filter` on row 10's 240 s tier) |
| 0a | velnor-gen, `binary(=it)`: `generator_check::plain::every_regular_rust_file_of_the_repository_that_is_plain_has_no_read` | 60 s | 1 | yes | yes |
| 0b | velnor-ci: `plan_generator_check::` | 120 s | 3 | yes | yes |
| 1 | velnor-gen, `binary(=it)`: `io_release_cargo_include::a_cargo_config_include_is_refused_in_every_form_in_a_real_repository`, `io_release_cargo_include::a_cargo_config_key_off_the_harmless_list_is_refused_in_a_real_repository`, `io_release_cargo_include::a_cargo_config_of_harmless_keys_is_accepted_in_a_real_repository`, `io_release_symlink::a_committed_cargo_symlink_hiding_a_credential_provider_is_refused_in_a_real_repository`, `io_release_ruleset_lock_version::the_ruleset_command_refuses_a_lock_version_of_a_released_member`, `io_release_nested_toolchain::a_root_toolchain_taken_from_a_path_is_refused_in_a_real_repository`, `golden_env::the_update_switch_leaves_the_expected_files_alone_when_it_is_zero`, `golden_env::the_update_switch_rewrites_the_expected_files_when_it_is_one`, `golden_env::the_update_switch_leaves_the_ruleset_alone_when_it_is_zero`, `golden_env::the_update_switch_rewrites_the_ruleset_when_it_is_one`, `cache_mode_default::no_generated_job_leaves_the_cache_mode_to_the_default` | 60 s | 1 | yes | yes |
| 1a | velnor-gen: `download_retry::a_release_metadata_download_that_fails_midway_is_retried_without_its_partial_bytes` | 60 s | 1 | yes | yes |
| 2 | velnor-gen: `helper_tool_paths::setup_records_non_default_tools_and_rendered_calls_use_them` | 60 s | 1 | yes | yes |
| 3 | velnor-gen, `binary(=it)`: `io_freshness::generate_rejects_a_build_script_that_is_a_filesystem_symlink`, `io_identity::a_checkout_without_an_origin_keeps_its_schedule_when_renamed`, `io_identity::generate_refuses_a_hand_written_workflow_with_a_forged_marker`, `io_identity::generate_still_removes_a_genuinely_generated_stale_workflow`, `io_identity::local_origin_generates_when_the_schedule_does_not_need_the_identity`, `io_identity::local_origin_is_rejected_when_a_hashed_schedule_needs_the_identity`, `io_identity::repository_case_does_not_change_schedule_identity`, `io_identity::schedules_use_the_remote_repository_and_transport_independent_identity`, `io_untracked_config::an_untracked_config_is_refused_by_generate_and_check_and_names_the_file`, `no_test_only_flags::no_rendered_workflow_carries_the_test_only_fetch_flags`, `tools_anchor_size::a_twenty_one_root_parallel_workflow_with_a_read_per_job_is_refused_and_one_read_renders`, `no_programs::git_scan::only_io_test_modules_start_git` | 60 s | 1 | yes | yes |
| 3a | velnor-gen, `binary(=it)`: `io_mise_trust::generate_and_check_run_cargo_metadata_in_an_untrusted_mbx_checkout_without_a_manual_trust` | 60 s | 1 | no | yes |
| 4 | velnor-gen, `binary(=it)`: `golden::every_sample_repository_renders_exactly_its_expected_files`, `fork_fence_invariant::every_job_of_every_sample_that_a_pull_request_reaches_is_fenced`, `trim_job::publication::no_job_of_any_sample_that_can_run_on_a_pull_request_or_merge_group_holds_actions_write`, `unused_anchors::no_rendered_sample_workflow_has_an_anchor_nobody_aliases`, `token_order::no_job_holds_a_token_after_a_step_that_runs_checkout_code`, `repo_sample::the_recorded_repository_sample_has_a_root_per_workspace_with_the_members_cargo_reports`, `nested_target_dir::no_root_of_any_sample_builds_inside_a_package_directory_from_the_new_helper`, `mbx_compiling_only::every_sample_job_that_installs_tools_sets_the_mbx_cache_dir_at_0_1_112` | 60 s | 1 | yes | yes |
| 5 | velnor-ci: the `io_*` test modules `io_restore_cargo::`, `io_restore_cargo_dirs::`, `io_restore_cold_cargo::`, `io_raw_paths::`, `io_cold_targets::`, `io_shared_targets::`, `io_foreign_targets::`, `io_restored_targets::`, `io_nested_targets::`, `io_snapshot_storage::`, `io_inputs_scope::`, `io_inputs_batch::`, `io_inputs_spec::`, `io_scope_cache::`, `io_scope_cache_races::`, `io_scope_cache_paths::`, except the two `io_scope_cache::` tests of row 10a | 60 s | 1 | yes | no |
| 6 | velnor-ci: `audit::migration::targets::a_cross_target_created_by_cargo_at_the_source_root_does_not_hide_source_changes`, `audit::migration::nextest_discovery_compiles_first_and_executes_the_tests_once`, `audit::stale_run::an_input_changed_after_its_run_names_the_input_and_the_stale_unit` | 60 s | 1 | yes | yes |
| 6a | velnor-ci: `audit::build_script_source::` | 60 s | 4 | yes | yes |
| 7 | velnor-ci: `crates_mirror`, with `success-output = "immediate"` and `threads-required = "num-test-threads"` | 60 s | 4 | yes | yes |
| 8 | velnor-ci: `plan_reads_each_roots_sources_to_decide_the_doctest_and_documentation_steps` | 60 s | 4 | yes | yes |
| 9 | velnor-ci: `delta_baseline::` | 60 s | 1 | yes | yes |
| 9a | velnor-ci: `homebrew_update::cli_` (each starts the real binary against a loopback server) | 60 s | 1 | yes | yes |
| 10 | velnor-ci: `audit::bounds::` | 60 s | 4 | yes | yes |
| 10a | velnor-ci: `io_scope_cache::changed_checkout_inputs_or_identity_refuse_scope_reuse`, `io_scope_cache::malformed_or_missing_scope_caches_refuse_save_and_remove_the_old_snapshot` (slow under parallel load, so the period is larger and there is no retry) | 60 s | 1 | yes | yes |
| 11 | velnor-ci: `audit::freshness::distinct_declared_trees_cannot_exceed_the_audit_scan_budget`, `audit::freshness::repeated_directory_declarations_share_the_audit_scan_budget`, `audit::inventory::directly_named_files_do_not_consume_the_directory_walk_budget`, `io_plan_docs::plan_treats_sources_over_the_total_size_bound_as_possibly_holding_docs`, `release_manifests::an_excluded_example_and_a_nested_workspace_are_not_packages_of_the_root`, `resolve_qualification::every_recorded_case_matches_the_legacy_op` | 60 s | 1 | yes | yes |
| 11c | velnor-ci: `cache_prune_fresh::` | 60 s | 1 | yes | yes |
| 11a | velnor-ci: every other test whose name starts with `audit::` (an `audit::` test that an earlier row names keeps that row) | 60 s | 2 | yes | yes |
| 11b | velnor-ci: the broad module list of `.config/nextest.toml` (the `io_*`, `delta*`, `prepare*`, `resolve_*`, `run_*`, `cache*`, `plan_*`, `fetch*`, `check_*` and `artifact_stage*` modules and the other modules that override names; the file holds the full list), except the tests of an earlier row | 60 s | 1 | yes | yes |
| 12 | velnor-gen, `binary(=it)`: every test whose name starts with `setup_action` (the `setup_action`, `setup_action_cache`, `setup_action_orphans`, `setup_action_owner`, `setup_action_swap` and `setup_action_tool_cache` modules; the orphan tests wait up to 120 s in the worst case) | 60 s | 4 | yes | no |
| 12a | The tests of row 12, under `profile.ci` only (a loaded cluster runner needs more headroom than a developer machine) | 60 s | 5 | no | yes |
| 12b | test group `setup-action` (`max-threads = 2`): the tests of row 12 and `helper_tool_paths::setup_records_non_default_tools_and_rendered_calls_use_them`; not a timeout, so it sets no period | n/a | n/a | yes | yes |
| 13 | velnor-gen, `binary(=it)`: `needs_size::saving_lane_outputs_fit_the_required_context_bound_and_reject_an_oversized_context` (matched by its name, so it also covers the `needs_size::realized::` path) | 60 s | 1 | yes | yes |
| 14 | velnor-gen, `binary(=it)`: `concurrency::` (every test in the `concurrency` module), `crates_mirror::mirror_is_explicit_scoped_and_precedes_every_job_tools`, `declared_command_wrappers::wrappers_cannot_hide_a_repository_script_from_the_write_token_rule`, `job_trust_boundary::no_token_or_verdict_step_follows_repository_code_in_the_same_job` | 60 s | 1 | yes | yes |
| 15 | velnor-gen, `binary(=it)`: `needs_size::cache_context_is_bounded_from_its_producers_without_unrelated_plan_outputs`, `helper_perl_environment::trusted_launcher_preserves_helper_arguments_and_failure_status`, `helper_perl_environment::trusted_shasum_ignores_perl_startup_and_inherited_launcher_poison`, `helper_integrity::rendered_commands_ignore_path_shadows_and_refuse_a_replaced_helper`, `helper_startup::trusted_invocations_ignore_bash_env_startup`, `helper_startup::trusted_invocations_ignore_imported_exec_functions`, `helper_startup::trusted_invocations_ignore_imported_shell_options`, `release_yml_raw::provenance_is_written_only_for_a_strict_sidecar`, `ruleset::the_help_one_liner_stops_at_the_first_failed_post`, `declared_command_wrappers::wrappers_cannot_hide_a_helper_call` (each ran past 1.5 s on a loaded host) | 60 s | 1 | yes | yes |
| 16 | velnor-ci: `run::run_returns_when_the_command_exits_although_a_background_process_keeps_its_pipes_open`, `run::run_waits_for_all_open_pipes_within_one_shared_grace_period`, `run_process::tests_run::run_withholds_counts_when_a_descendant_keeps_the_summary_pipe_open`, `run_process::tests_run::run_writes_no_counts_when_a_held_pipe_never_printed_a_summary`, `run_nextest_output::run_writes_no_counts_when_a_held_pipe_never_printed_a_summary`, `homebrew_dispatch::dispatch_times_out_without_retry` (each waits on a 5 s grace, a held pipe, or a 15 s HTTP timeout) | 60 s | 1 | yes | yes |
| 16a | velnor-gen, `binary(=it)`: `drift::the_workflows_committed_in_this_repository_are_what_its_own_config_generates`, `drift::the_externals_list_of_this_repository_covers_the_generator_closure`, `io_generated_check_repo::a_hand_edited_and_resealed_workflow_makes_velnor_gen_check_exit_one_naming_the_file`, `io_generated_check_repo::an_unsealed_hand_edit_is_refused_and_a_regenerated_workflow_passes_again` (each renders the whole repository or runs the real binary several times) | 60 s | 1 | yes | yes |
| 16b | velnor-ci: `audit::real_includes::`, `docs_only_plan::a_docs_only_change_plans_by_the_helper_the_pin_names` | 60 s | 5 | yes | yes |
| 16c | velnor-ci: `audit::build_directory::a_build_command_naming_a_build_directory_is_refused`, `audit::groups::a_real_grouped_build_passes_the_audit`, `audit::groups::a_real_grouped_build_passes_the_audit_through_a_symlinked_root`, `audit::per_root::a_per_root_audit_compares_only_the_lock_lines_of_its_own_packages`, `plan_diff::a_check_id_outside_the_identifier_alphabet_is_refused`, `plan_main::a_push_reads_the_base_lock_while_it_fits_and_selects_everything_past_the_byte_budget`, `io_plan_groups::plan_outputs_one_run_or_skip_per_group_and_root`, `plan_main_groups::` | 60 s | 1 | yes | yes |
| 16d | velnor-ci: `plan_diff::every_recorded_case_matches_the_legacy_op` | 60 s | 1 | yes | yes |
| 16g | velnor-ci: `run::run_keeps_each_stream_and_every_byte_and_appends_one_record_per_command`, `io_target_case::checkout_under_a_cargo_ancestor_still_saves_its_default_target` | 60 s | 1 | yes | yes |
| 16h | velnor-ci: `mise_version_plan::a_change_to_mise_version_runs_the_velnor_gen_tests_that_read_it` | 60 s | 1 | yes | yes |
| 16i | velnor-ci: `configuration_targets::configuration_targets_rejects_incomplete_workspace_metadata_before_checks`, `configuration_targets::configuration_targets_reports_unknown_when_feature_contexts_are_ambiguous`, `configuration_targets::contexts::configuration_targets_scopes_hazardous_edges_to_transitive_dependencies`, `configuration_targets::contexts::configuration_targets_uses_global_uncertainty_for_unbounded_graphs` | 60 s | 1 | yes | yes |
| 16j | velnor-gen, `binary(=it)`: the four `step_refs_sweep::every_steps_reference_` tests, `step_refs_shapes::`, `step_refs_release_shapes::` | 60 s | 1 | yes | yes |
| 16k | velnor-ci: `cache_credential_scrub_cargo::a_restored_git_database_without_hooks_fetch_head_or_logs_still_serves_real_cargo` | 60 s | 1 | yes | yes |
| 16l | velnor-ci: `io::early_list_dir::tests::the_real_probe_is_not_defeated_by_processes_spawned_concurrently` | 60 s | 1 | yes | yes |
| 16m | velnor-ci: every other test of `binary(=it)` | 60 s | 1 | yes | yes |
| 16n | velnor-gen, `binary(=it)`: every test of the `io_homebrew_workflow` module (each copies a sample into a temporary Git repository and runs the real binary one to three times) | 60 s | 1 | yes | yes |
| 17 | catch-all for the velnor-ci, velnor-gen, velnor-model, velnor-release, velnor-render and velnor-rust packages | 60 s | 1 | yes | yes |
| 18 | velnor-runner-host: every test | 60 s | 3 | yes | yes |

For each setting, nextest uses the first override that matches the test: it checks the overrides of the running profile first, then those of `profile.default`, each in file order. Row 17 matches every test of its packages, so it decides a test's timeout only when no other row's override matches that test, under both profiles. `profile.ci` has no catch-all of its own and takes row 17 from `profile.default`. A test that builds a temporary repository and runs real git, such as `io_ruleset::the_binary_prints_the_golden_ruleset_for_a_repository_that_holds_the_sample`, matches no other row and gets the 60 s limit under both profiles.

### Test groups and thread claims

These overrides set no timeout. `profile.ci` inherits each of them from `profile.default`.

| Tests | Setting |
|---|---|
| `binary(sandbox_live)`: every test whose name contains `limits::` | test group `sandbox-disk` (`max-threads = 1`) |
| `binary(sandbox_live)`: every test whose name contains `network::`, `conntrack::` or `slots::` | test group `sandbox-net` (`max-threads = 1`) |
| `binary(sandbox_live)`: the fifteen `conntrack::`, `slots::`, `cleanup::`, `processes::`, `limits::` and `start::` tests that the override names | `threads-required = "num-cpus"` |
| `binary(local_host_public)` and `binary(local_pair_public)` | test group `docker-networks` (`max-threads = 4`), `success-output = "immediate"` |
| velnor-local, `binary(=it)`: `removal_audit::` | `success-output = "immediate"` |
| velnor-ci: the `io_scope_cache*`, `io_inputs_batch`, `io_report::target_identity`, `io_report::wrapped`, `io_restore_cargo`, `io_restore_cold_cargo`, `prepare` and `plan_main_groups` modules | test group `velnor-ci-serial` (`max-threads = 1`) |
| velnor-resource-probe, `binary(=job_hook_public)` | test group `probe-cleanup-observer-serial` (`max-threads = 1`) |
| velnor-resource-probe: `cleanup_observer_scan::cleanup_observer_held_descriptor::a_descriptor_held_outside_the_pair_namespace_is_an_owned_reference` | `threads-required = "num-test-threads"` |

## Samples

A sample is a folder `samples/<name>/` with `view/` (the files the generator reads), `manifests.txt` (the tracked `Cargo.toml` and `Cargo.lock` paths, the tracked files under the `inputs` of an `[[image]]`, and the `build_setup` script of each `[[binaries]]` entry of `.velnor/release.toml`, recorded as a path only and never copied into `view/`), `symlinks.txt` (the tracked symbolic links, which may be empty but must be a regular file), `cargo-metadata/<root>.json` (recorded output) and `expected/` (the files the generator must write). A sample without `symlinks.txt` is rejected, and a sample that records a symbolic link where the generator reads a file is rejected too, because a live checkout with that link is refused. A symbolic link at a Rust source path is the exception: the generator does not read it, and the crate that holds it is selected by any change, because the file it points at is unknown.

Recording refuses a `build_setup` script that is a symbolic link or a submodule, because the record stores neither a submodule nor the content of a script.

Record a sample from a real checkout. Never type one by hand.

```sh
cargo run -p velnor-gen -- --root . record-sample <checkout> <name>
```

Add one sample for each behavior a change introduces, not one for each case. After a change of the output, rewrite `expected/` and review its diff in the pull request, because that diff is the review of what users get. The tests only compare; they never write a golden. The command that rewrites every sample is explicit and refuses to run under CI:

```sh
cargo run -p velnor-gen -- --root . bless
```

`bless` refuses when `CI` or `GITHUB_ACTIONS` is set, renders every sample before it writes anything (a render error leaves the tree untouched), rewrites only the files that differ, removes orphans under `expected/`, and prints each path it writes or removes. `--root` must itself contain `generator/samples`: `bless` does not search the directories above it. It stages every changed file next to its target before it renames any of them, so a write failure leaves every sample unchanged. `bless_command` drives the command, including under `CI=true`.

The tests never write the tree. The planned job `lint-test-clean-tree` of `.github/workflows/ci.yml` (the `[[lint]]` entry `test-clean-tree` of `.velnor/rust-ci.toml`; the `Required` check waits for it) runs the mise task `test-clean-tree` on a pull request only when the plan finds a changed file under `crates/` or in another path the `velnor-gen` tests read (`inputs` of the entry; `io_repository_checks_clean_tree::the_inputs_of_the_ci_job_cover_every_repository_path_the_velnor_gen_tests_read` scans the test sources for repository paths and fails when one is not covered) or in the files the plan always counts (`mise.toml`, `mise.lock`, `.velnor/rust-ci.toml`, `ci.yml`), and on every push, merge group, schedule and dispatch. The task runs `tree-clean-record` (`HEAD`, a digest of the `config` file and the `hooks` of the common git directory, the shared one in a linked worktree, and a digest of the path, kind and content of every entry inside each gitlink directory), then `cargo nextest run --locked -j 4 -p velnor-gen`, then `tree-clean-verify`, which fails when `HEAD` moved, the config, a hook or a gitlink digest changed, a file is hidden with `assume-unchanged` or `skip-worktree`, a tracked file differs from the starting commit, or `git status --porcelain --untracked-files=all --ignored=matching` lists anything but `target` (a directory, or the symlink a runner leaves there). A missing baseline fails the task. Run it locally with `mise run test-clean-tree`. The scope is the `velnor-gen` crate only; a test in another crate that writes into the tree is tracked in [#3792](https://github.com/tailrocks/velnor-new/issues/3792).

The only writer of the job-trust shape files is `mise run job-shapes` (an ignored test, `write_the_job_shapes`): it rewrites `crates/velnor-gen/tests/data/job-trust/shapes/*.json` from the committed workflows, one whole-job shape per exception, and removes shape files that no exception names. The trust tests only compare.

The check `generator-samples` lints every `expected/` workflow with `jactionlint`.

The golden tests read the samples from `VELNOR_GOLDEN_SAMPLES_ROOT` when it is set, so a test can run the golden binary against a temporary copy of a sample.
