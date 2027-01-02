// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::CargoLock;

const MULTI_REVISION: &str = r#"version = 4

[[package]]
name = "repo-a"
version = "0.1.0"
dependencies = [
 "core-lib 0.3.0 (git+https://github.com/acme/core-lib?branch=main)",
 "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111)",
 "org-proto 0.2.0 (git+https://github.com/acme/org-proto?rev=2222222222222222222222222222222222222222)",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[package]]
name = "org-proto"
version = "0.2.0"
source = "git+https://github.com/acme/org-proto?rev=2222222222222222222222222222222222222222#bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
dependencies = [
 "core-lib 0.3.0 (git+https://github.com/acme/core-lib?branch=main)",
]

[[package]]
name = "core-lib"
version = "0.3.0"
source = "git+https://github.com/acme/core-lib?branch=main#cccccccccccccccccccccccccccccccccccccccc"
"#;

const SAME_REVISION_TWO_COMMITS: &str = r#"version = 4

[[package]]
name = "repo-a"
version = "0.1.0"
dependencies = [
 "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111)",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;

fn lock_with_reference(reference: &str) -> String {
    format!(
        r#"version = 4

[[package]]
name = "repo-a"
version = "0.1.0"
dependencies = [
 "{reference}",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#
    )
}

#[test]
fn duplicate_git_revisions_without_commit_fragments_resolve_by_version_and_base_source() {
    let lock = CargoLock::parse(MULTI_REVISION).expect("lock parses");
    assert_eq!(lock.packages.len(), 4);
    assert_eq!(lock.packages[0].dependencies, vec![3, 1, 2]);
    assert_eq!(lock.packages[1].dependencies, Vec::<usize>::new());
    assert_eq!(lock.packages[2].dependencies, vec![3]);
    assert!(crate::private_sources::cacheable_private_lock(MULTI_REVISION).expect("cacheable"));
}

#[test]
fn a_reference_with_a_commit_fragment_matches_only_that_exact_commit() {
    let exact = "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa)";
    let lock = CargoLock::parse(&lock_with_reference(exact)).expect("exact commit resolves");
    assert_eq!(lock.packages[0].dependencies, vec![1]);

    let other = "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb)";
    let lock = CargoLock::parse(&lock_with_reference(other)).expect("other commit resolves");
    assert_eq!(lock.packages[0].dependencies, vec![2]);

    let missing = "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#dddddddddddddddddddddddddddddddddddddddd)";
    let error = CargoLock::parse(&lock_with_reference(missing)).expect_err("unknown commit");
    assert!(error.to_string().contains("exactly one package"), "{error}");
}

#[test]
fn a_reference_without_a_commit_fragment_is_ambiguous_when_commits_differ() {
    let error = CargoLock::parse(SAME_REVISION_TWO_COMMITS).expect_err("two commits match");
    assert!(error.to_string().contains("exactly one package"), "{error}");

    let versionless = "org-proto (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111)";
    let error = CargoLock::parse(&lock_with_reference(versionless)).expect_err("two commits match");
    assert!(error.to_string().contains("exactly one package"), "{error}");

    for reference in [
        "org-proto",
        "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111)",
    ] {
        let unique = format!(
            r#"version = 4

[[package]]
name = "repo-a"
version = "0.1.0"
dependencies = [
 "{reference}",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
"#
        );
        let lock = CargoLock::parse(&unique).expect("unique reference resolves");
        assert_eq!(lock.packages[0].dependencies, vec![1], "{reference}");
    }
}

#[test]
fn only_hex_git_commit_fragments_are_stripped() {
    let non_git = r#"version = 4

[[package]]
name = "repo-a"
version = "0.1.0"
dependencies = [
 "org-proto 0.1.0 (registry+https://example.invalid/index)",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "registry+https://example.invalid/index#abcdef"
"#;
    assert!(CargoLock::parse(non_git).is_err());

    let not_hex = r#"version = 4

[[package]]
name = "repo-a"
version = "0.1.0"
dependencies = [
 "org-proto 0.1.0 (git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111)",
]

[[package]]
name = "org-proto"
version = "0.1.0"
source = "git+https://github.com/acme/org-proto?rev=1111111111111111111111111111111111111111#nothex"
"#;
    assert!(CargoLock::parse(not_hex).is_err());
}
