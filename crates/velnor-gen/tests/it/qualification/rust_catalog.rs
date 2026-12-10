// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{MBX_SCRIPT, TestResult, read};

#[test]
fn both_rust_verifiers_catalog_the_channel_manifest_of_the_policy_rust() -> TestResult {
    let policy: toml::Table = read(".velnor/version-policy.toml")?.parse()?;
    let rust = policy
        .get("tools")
        .and_then(|tools| tools.get("rust"))
        .and_then(toml::Value::as_str)
        .ok_or("version-policy.toml [tools] pins no rust")?;
    for path in [MBX_SCRIPT, "qualification/stable-sources-verify-rust.sh"] {
        assert!(
            read(path)?.contains(&format!("{rust}) want=")),
            "{path} has no channel-manifest digest for Rust {rust}, so it would refuse the policy pin"
        );
    }
    Ok(())
}
