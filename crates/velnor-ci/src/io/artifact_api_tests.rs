// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use super::{Bound, TRANSFER_TIMEOUT};
use crate::io::http::DEFAULT_TIMEOUT;

#[test]
fn the_reuse_bound_is_a_thirty_second_single_attempt_and_the_default_is_untouched() {
    assert_eq!(Bound::REUSE.timeout, Duration::from_secs(30));
    assert_eq!(Bound::REUSE.attempts, 1);
    assert_eq!(Bound::DEFAULT.timeout, DEFAULT_TIMEOUT);
    assert_eq!(Bound::DEFAULT.attempts, 3);
}

#[test]
fn only_the_sealed_bound_gives_a_download_the_thirty_minutes_the_sealed_upload_gets() {
    assert_eq!(Bound::SEALED.download_timeout, Duration::from_mins(30));
    assert_eq!(Bound::SEALED.download_timeout, TRANSFER_TIMEOUT);
    assert_eq!(Bound::SEALED.timeout, DEFAULT_TIMEOUT);
    assert_eq!(Bound::DEFAULT.download_timeout, DEFAULT_TIMEOUT);
    assert_eq!(Bound::REUSE.download_timeout, Duration::from_secs(30));
}
