// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Bound, RunApi, RunContext};
use crate::github::Repo;

#[test]
fn the_api_of_sources_open_downloads_with_the_sealed_bound() {
    let ctx = RunContext {
        repo: Repo::parse("acme/lib").expect("repo"),
        run_id: 1,
        attempt: 1,
    };
    let api = RunApi::new("http://127.0.0.1:9".to_owned(), "token".to_owned(), ctx);
    assert!(
        format!("{api:?}").contains(&format!("bound: {:?}", Bound::SEALED)),
        "{api:?}"
    );
}
