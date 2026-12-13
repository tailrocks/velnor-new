// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::child_root;
use crate::fixtures::TestResult;
use crate::{child, organization};

macro_rules! organization_test {
    ($name:ident => $run:path) => {
        #[test]
        fn $name() -> TestResult<()> {
            match child_root() {
                Some(root) => child::run(&root),
                None => $run(concat!("organization_cases::", stringify!($name))),
            }
        }
    };
}

organization_test!(rust_runner_controller_holds_a_same_named_organization_set_nobody_recorded => organization::holds_a_matching_set_nobody_recorded);
organization_test!(rust_runner_controller_adopts_an_organization_set_after_a_recorded_intent => organization::adopts_a_set_after_a_recorded_intent);
organization_test!(rust_runner_controller_records_its_intent_before_creating_an_organization_set => organization::records_the_intent_before_it_creates_a_set);
organization_test!(rust_runner_controller_refuses_an_organization_set_recorded_for_another_id => organization::refuses_a_set_the_record_assigns_to_another_id);
organization_test!(rust_runner_controller_refuses_an_organization_set_with_other_labels => organization::refuses_a_set_with_other_labels);
organization_test!(rust_runner_controller_forgets_its_intent_after_a_refused_create => organization::forgets_its_intent_after_a_refused_create);
organization_test!(rust_runner_controller_refuses_a_created_set_that_keeps_other_labels => organization::refuses_a_created_set_that_keeps_other_labels);
organization_test!(rust_runner_controller_holds_a_recorded_set_the_listing_does_not_show => organization::holds_a_recorded_set_the_listing_does_not_show);
organization_test!(rust_runner_controller_holds_a_repository_set_listed_under_another_id_than_its_record => organization::holds_a_repository_set_listed_under_another_id_than_its_record);
organization_test!(rust_runner_serves_again_after_the_full_recovery_of_a_recorded_set_the_listing_does_not_show => organization::serves_again_after_the_full_recovery_of_a_recorded_set_the_listing_does_not_show);
organization_test!(rust_runner_serves_again_after_the_full_recovery_of_a_set_listed_under_another_id => organization::serves_again_after_the_full_recovery_of_a_set_listed_under_another_id);
