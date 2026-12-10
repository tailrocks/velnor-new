// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::PathBuf;

use super::MBX_SCRIPT;
use crate::declared_fixture::TestResult;

const VERIFIERS: [&str; 2] = [MBX_SCRIPT, "qualification/stable-sources-verify-rust.sh"];

fn read(path: &str) -> Result<String, Box<dyn Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    Ok(fs::read_to_string(root.join(path))?)
}

fn policy_text(policy: &str, keys: &[&str]) -> Result<String, Box<dyn Error>> {
    let policy: toml::Table = policy.parse()?;
    let (first, rest) = keys.split_first().ok_or("no policy key")?;
    let mut value = policy.get(*first);
    for key in rest {
        value = value.and_then(|table| table.get(*key));
    }
    value
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("version-policy.toml has no {}", keys.join(".")).into())
}

fn check_digest(rust: &str, digest: &str) {
    assert_eq!(
        digest.len(),
        64,
        "the digest of Rust {rust} is not a sha256"
    );
    assert!(
        digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "the digest of Rust {rust} is not lower-case hex"
    );
}

fn digest_after_row(script: &str, rust: &str) -> Option<String> {
    let after = script.split_once(&format!("{rust}) want="))?.1;
    Some(
        after
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .collect::<String>(),
    )
}

#[test]
fn both_rust_verifiers_catalog_the_channel_manifest_digest_of_the_policy_rust() -> TestResult {
    let policy = read(".velnor/version-policy.toml")?;
    let rust = policy_text(&policy, &["tools", "rust"])?;
    let digest = policy_text(&policy, &["rust_channel_manifests", rust.as_str()])?;
    check_digest(&rust, &digest);
    let row = format!("{rust}) want={digest};;");
    for path in VERIFIERS {
        assert!(
            read(path)?.contains(&row),
            "{path} has no row `{row}` for the policy Rust"
        );
    }
    Ok(())
}

#[test]
fn a_verifier_row_for_a_rust_release_carries_one_digest_in_both_scripts() -> TestResult {
    let policy = read(".velnor/version-policy.toml")?;
    let rust = policy_text(&policy, &["tools", "rust"])?;
    let mut digests = Vec::new();
    for path in VERIFIERS {
        digests.push(
            digest_after_row(&read(path)?, &rust)
                .ok_or_else(|| format!("{path} has no row for Rust {rust}"))?,
        );
    }
    assert_eq!(digests[0], digests[1]);
    assert_eq!(
        digests[0],
        policy_text(&policy, &["rust_channel_manifests", rust.as_str()])?
    );
    Ok(())
}
