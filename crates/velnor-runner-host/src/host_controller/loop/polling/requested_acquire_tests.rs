// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[path = "requested_acquire_tests/concurrency.rs"]
mod concurrency;
#[path = "requested_acquire_tests/curl.rs"]
mod curl;
#[path = "requested_acquire_tests/fixture.rs"]
mod fixture;
#[path = "requested_acquire_tests/migration.rs"]
mod migration;
#[path = "requested_acquire_tests/no_post.rs"]
mod no_post;
#[path = "requested_acquire_tests/restart_poll.rs"]
mod restart_poll;
#[path = "requested_acquire_tests/rows.rs"]
mod rows;
#[path = "requested_acquire_tests/tests.rs"]
mod tests;

pub(super) type TestResult<T> = Result<T, Box<dyn std::error::Error>>;
