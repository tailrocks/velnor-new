// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

macro_rules! public_tests {
    ($($name:ident => $run:path,)*) => {
        $(public_test!($name, $run);)*
    };
}

public_tests! {
    rust_runner_retired_connection_renews_its_bearer => renewal::run,
    rust_runner_restart_closes_a_session_whose_bearer_expired => renewal::serving_close,
    rust_runner_detach_of_a_replaced_connection_does_not_wait_for_the_held_replacement
        => claimant::held_replacement,
    rust_runner_detach_of_a_connection_that_is_still_configured_never_deletes
        => claimant::still_configured,
    rust_runner_global_drain_counts_a_wedged_job_dir
        => global_drain::wedged,
    rust_runner_global_drain_proves_a_clean_host => global_drain::clean,
    rust_runner_startup_close_renews_the_admin_token_after_a_visibility_change
        => startup::close_renews_the_admin_token_after_a_visibility_change,
    rust_runner_startup_close_refuses_a_repository_with_another_id
        => startup::close_refuses_a_repository_with_another_id,
    rust_runner_serving_renewal_keeps_the_visibility_check => renewal::serving_keeps_the_visibility_check,
    rust_runner_startup_close_holds_a_404_without_renewing => renewal::startup_404,
    rust_runner_retired_close_renews_an_expired_bearer => renewal::retired_close,
    rust_runner_swept_census_waits_for_the_clear_of_a_connection => swept_clear::run,
    rust_runner_swept_census_does_not_list_a_connection_whose_set_step_failed_transiently
        => swept_clear::transient_set_failure,
    rust_runner_detach_deletes_the_set_when_the_repository_changed_visibility
        => detach_visibility::run,
    rust_runner_removed_failing_connection_stops_degrading_the_host => session_failing::run,
    rust_runner_drain_wait_proves_every_slot_cleaned_by_a_fresh_census => drain_wait::run,
    rust_runner_disconnect_drains_one_connection_and_removes_its_set => disconnect::run,
    rust_runner_disconnect_deletes_only_an_unclaimed_set_it_created => disconnect_set::run,
    rust_runner_disconnect_leaves_a_set_it_did_not_create => last_connection::run,
    rust_runner_doctor_probe_names_each_failed_check => doctor_probe::run,
    rust_runner_connection_drain_and_reconnect_follow_the_census_of_the_controller
        => connection_drain::run,
    rust_runner_detach_stops_at_its_budget_and_ignores_an_organization_set_of_the_same_name
        => detach_scope::run,
    rust_runner_removed_connection_closes_its_session_once_idle_and_retries_a_failed_close
        => retire::removal,
    rust_runner_restarts_when_a_removal_comes_with_another_change => retire::restart,
    rust_runner_detach_hands_the_set_to_the_connection_that_replaced_it => claimant::run,
    rust_runner_disconnect_removes_a_set_whose_create_response_was_lost => lost_create::run,
    rust_runner_controller_holds_a_recorded_set_the_listing_does_not_show
        => organization::holds_a_recorded_set_the_listing_does_not_show,
    rust_runner_controller_holds_a_repository_set_listed_under_another_id_than_its_record
        => organization::holds_a_repository_set_listed_under_another_id_than_its_record,
    rust_runner_serves_a_connection_again_when_its_removal_is_reverted_before_the_close
        => retire::revert,
    rust_runner_detach_holds_the_set_while_the_replacing_connection_has_another_record
        => claimant::conflict,
    rust_runner_detach_waits_for_a_reconciled_census => claimant::unreconciled,
    rust_runner_startup_holds_a_changed_config_until_every_session_is_closed
        => startup::holds_a_changed_config_until_the_session_is_closed,
    rust_runner_startup_counts_a_404_after_a_timed_out_close_as_closed
        => startup::counts_a_404_after_a_timed_out_close_as_closed,
    rust_runner_startup_renews_the_admin_token_while_it_retries_a_close
        => startup::renews_the_admin_token_while_it_retries_a_close,
    rust_runner_retired_connection_counts_a_404_after_a_timed_out_close_as_closed
        => retire::closes_after_a_timeout_and_a_404,
    rust_runner_retired_connection_holds_a_404_on_its_first_close
        => retire::holds_a_first_attempt_404,
    rust_runner_stop_counts_a_404_after_a_timed_out_retired_close_as_closed
        => retire::stop_counts_a_404_after_a_timed_out_close_as_closed,
    rust_runner_stop_holds_a_404_on_a_first_close => retire::stop_holds_a_first_attempt_404,
    rust_runner_serves_again_after_the_full_recovery_of_a_recorded_set_the_listing_does_not_show
        => organization::serves_again_after_the_full_recovery_of_a_recorded_set_the_listing_does_not_show,
    rust_runner_serves_again_after_the_full_recovery_of_a_set_listed_under_another_id
        => organization::serves_again_after_the_full_recovery_of_a_set_listed_under_another_id,
}
