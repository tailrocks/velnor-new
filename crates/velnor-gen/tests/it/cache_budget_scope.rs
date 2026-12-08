// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cache_budget::{DAY, anchored_tools, plan};
use velnor_rust::CacheEntry;

#[test]
fn scoped_tools_generations_are_retained_per_scope_and_malformed_scopes_are_unknown() {
    let scoped = |id: u64, scope: &str| CacheEntry {
        key: format!("velnor-tools-Linux-X64-mise2026.11.10-scope{scope}-{id:064x}"),
        ..anchored_tools(id, 8 * DAY)
    };
    let entries = [
        scoped(1, "aaaaaaaaaaaaaaaa"),
        scoped(2, "aaaaaaaaaaaaaaaa"),
        scoped(3, "aaaaaaaaaaaaaaaa"),
        scoped(4, "bbbbbbbbbbbbbbbb"),
        scoped(5, "bbbbbbbbbbbbbbbb"),
    ];
    assert_eq!(plan(&entries, 0), [1]);
    let malformed_versions = ["", "2026.11.10-rc1", "latest", "2026..11"];
    let malformed: Vec<_> = malformed_versions
        .iter()
        .enumerate()
        .map(|(index, version)| CacheEntry {
            key: format!(
                "velnor-tools-Linux-X64-mise{version}-scopeaaaaaaaaaaaaaaaa-{}",
                "a".repeat(64)
            ),
            ..anchored_tools(20 + index as u64, 8 * DAY)
        })
        .collect();
    for entry in &malformed {
        assert_eq!(
            velnor_rust::cache_family(&entry.key),
            velnor_rust::CacheFamily::Unknown
        );
    }
    assert_eq!(plan(&malformed, 0), Vec::<u64>::new());
    for scope in [
        "aaaaaaaaaaaaaaa",
        "aaaaaaaaaaaaaaaaa",
        "AAAAAAAAAAAAAAAA",
        "aaaaaaaaaaaaaaag",
        "",
    ] {
        let key = format!(
            "velnor-tools-Linux-X64-mise2026.11.10-scope{scope}-{}",
            "a".repeat(64)
        );
        assert_eq!(
            velnor_rust::cache_family(&key),
            velnor_rust::CacheFamily::Unknown,
            "{scope}"
        );
    }
    let scope_like_version = format!(
        "velnor-tools-Linux-X64-mise2026.11.10-scope-{}",
        "a".repeat(64)
    );
    assert_eq!(
        velnor_rust::cache_family(&scope_like_version),
        velnor_rust::CacheFamily::Unknown
    );
}
