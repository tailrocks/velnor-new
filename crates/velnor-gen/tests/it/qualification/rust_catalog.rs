// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{MBX_SCRIPT, TestResult, read};

const VERIFIERS: [&str; 2] = [MBX_SCRIPT, "qualification/stable-sources-verify-rust.sh"];

fn policy_text(keys: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
    let policy: toml::Table = read(".velnor/version-policy.toml")?.parse()?;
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

#[test]
fn both_rust_verifiers_catalog_the_channel_manifest_digest_of_the_policy_rust() -> TestResult {
    let rust = policy_text(&["tools", "rust"])?;
    let digest = policy_text(&["rust_channel_manifests", rust.as_str()])?;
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
    let rust = policy_text(&["tools", "rust"])?;
    let mut digests = Vec::new();
    for path in VERIFIERS {
        let text = read(path)?;
        let after = text
            .split_once(&format!("{rust}) want="))
            .ok_or_else(|| format!("{path} has no row for Rust {rust}"))?
            .1;
        digests.push(
            after
                .chars()
                .take_while(char::is_ascii_hexdigit)
                .collect::<String>(),
        );
    }
    assert_eq!(digests[0], digests[1]);
    assert_eq!(
        digests[0],
        policy_text(&["rust_channel_manifests", rust.as_str()])?
    );
    Ok(())
}
