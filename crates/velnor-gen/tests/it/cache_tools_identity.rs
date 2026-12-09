// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CacheKey, Host, ToolsAnchor, ToolsScope, ToolsTree};
use velnor_render::render_key_with_mise;

#[test]
fn scoped_tools_identity_canonicalizes_installed_targets_and_preserves_unscoped_keys() {
    let scoped = |targets: &[&str]| CacheKey::ScopedTools {
        host: Host,
        anchor: ToolsAnchor::Unanchored,
        tree: ToolsTree::Standard,
        scope: ToolsScope::new(targets.iter().copied()),
    };
    let ordered = scoped(&["aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"]);
    let permuted = scoped(&[
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
    ]);
    let different = scoped(&["aarch64-unknown-linux-gnu"]);
    assert_eq!(
        render_key_with_mise(&ordered, "2026.11.10").key,
        render_key_with_mise(&permuted, "2026.11.10").key
    );
    assert_ne!(
        render_key_with_mise(&ordered, "2026.11.10").key,
        render_key_with_mise(&different, "2026.11.10").key
    );
    let rendered = render_key_with_mise(&ordered, "2026.11.10").key;
    let scope = rendered
        .split("-mise2026.11.10-")
        .nth(1)
        .and_then(|suffix| suffix.split('-').next())
        .unwrap_or_else(|| unreachable!());
    assert_eq!(scope.len(), 21);
    assert!(scope.starts_with("scope"));
    assert!(scope[5..]
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)));

    let unscoped = CacheKey::Tools {
        host: Host,
        anchor: ToolsAnchor::Unanchored,
        tree: ToolsTree::Standard,
    };
    assert_eq!(
        render_key_with_mise(&unscoped, "2026.11.10").key,
        "velnor-tools-${{ runner.os }}-${{ runner.arch }}-mise2026.11.10-${{ hashFiles('mise.lock') }}"
    );
}
