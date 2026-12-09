// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{PRIVATE_CACHE_RECHECK_HELPER, PRIVATE_HANDOFF_HELPER};

#[test]
fn the_hand_off_floor_is_the_floor_of_the_private_save_recheck() {
    assert_eq!(PRIVATE_HANDOFF_HELPER, PRIVATE_CACHE_RECHECK_HELPER);
}
