// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::CacheKey;

use crate::rules::{RenderedStep, Value};

pub(super) const ANCHOR_STEP: &str = "toolsanchor";
pub(super) const READ_STEP: &str = "toolsread";
const ANCHOR_DIR: &str = "${{ runner.temp }}/velnor-tools-anchor";
const ANCHOR_RUN: &str = "${{ github.run_id }}-${{ github.job }}";
const ANCHOR_RUN_ATTEMPT: &str = "${{ github.run_id }}-${{ github.run_attempt }}-${{ github.job }}";

fn anchor_prefix(key: &CacheKey, mise_version: &str) -> String {
    crate::cache::render_key_with_mise(key, mise_version)
        .key
        .replacen("velnor-tools-", "velnor-tools-anchor-", 1)
}

pub(super) fn anchor_cache_step(
    action: &str,
    verb: &str,
    key: &CacheKey,
    mise_version: &str,
) -> RenderedStep {
    RenderedStep {
        id: (verb == "Restore").then(|| ANCHOR_STEP.to_owned()),
        name: format!("{verb} anchor"),
        shared: true,
        uses: Some(action.to_owned()),
        with: vec![
            ("path".to_owned(), Value::Expr(ANCHOR_DIR.to_owned())),
            (
                "key".to_owned(),
                Value::Expr(anchor_prefix(key, mise_version)),
            ),
        ],
        ..RenderedStep::default()
    }
}

pub(super) fn newest_anchor_step(
    action: &str,
    find: bool,
    attempt: bool,
    key: &CacheKey,
    mise_version: &str,
) -> RenderedStep {
    let prefix = format!("{}-", anchor_prefix(key, mise_version));
    let run = if attempt {
        ANCHOR_RUN_ATTEMPT
    } else {
        ANCHOR_RUN
    };
    let mut with = vec![
        ("path".to_owned(), Value::Expr(ANCHOR_DIR.to_owned())),
        ("key".to_owned(), Value::Expr(format!("{prefix}{run}"))),
    ];
    if find {
        with.push(("restore-keys".to_owned(), Value::Expr(prefix)));
    }
    RenderedStep {
        id: find.then(|| ANCHOR_STEP.to_owned()),
        name: if find {
            "Find the anchor"
        } else {
            "Save anchor"
        }
        .to_owned(),
        shared: true,
        uses: Some(action.to_owned()),
        with,
        ..RenderedStep::default()
    }
}

pub(super) fn read_step() -> RenderedStep {
    RenderedStep {
        id: Some(READ_STEP.to_owned()),
        name: "Read the anchor".to_owned(),
        shared: true,
        env: vec![(
            "VELNOR_ANCHOR_MATCHED".to_owned(),
            Value::Expr(format!(
                "${{{{ steps.{ANCHOR_STEP}.outputs.cache-matched-key }}}}"
            )),
        )],
        run: Some("velnor-ci tools-verify read".to_owned()),
        ..RenderedStep::default()
    }
}

#[cfg(test)]
mod tests {
    use velnor_model::{CacheKey, Host, ToolsAnchor, ToolsScope, ToolsTree};

    use super::{anchor_cache_step, newest_anchor_step};
    use crate::rules::Value;

    fn key(scope: Option<ToolsScope>) -> CacheKey {
        match scope {
            Some(scope) => CacheKey::ScopedTools {
                host: Host,
                anchor: ToolsAnchor::Unanchored,
                tree: ToolsTree::Standard,
                scope,
            },
            None => CacheKey::Tools {
                host: Host,
                anchor: ToolsAnchor::Unanchored,
                tree: ToolsTree::Standard,
            },
        }
    }

    fn value(step: &crate::rules::RenderedStep, name: &str) -> String {
        step.with
            .iter()
            .find_map(|(found, value)| match (found.as_str(), value) {
                (found, Value::Expr(value)) if found == name => Some(value.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn scoped_anchor_keys_carry_scope_without_changing_unscoped_keys() {
        let unscoped = key(None);
        let restore = anchor_cache_step("actions/cache/restore@v4", "Restore", &unscoped, "1.2.3");
        assert_eq!(
            value(&restore, "key"),
            "velnor-tools-anchor-${{ runner.os }}-${{ runner.arch }}-mise1.2.3-${{ hashFiles('mise.lock') }}"
        );

        let target_set = ToolsScope::new(["target-a"]);
        let signature = target_set.identity();
        let scoped_a = key(Some(target_set));
        let scoped_b = key(Some(ToolsScope::new(["target-b"])));
        let save = newest_anchor_step("actions/cache/save@v4", false, false, &scoped_a, "1.2.3");
        let saved_key = value(&save, "key");
        let find = newest_anchor_step("actions/cache/restore@v4", true, false, &scoped_a, "1.2.3");
        let restore_prefix = value(&find, "restore-keys");
        let other_key = value(
            &newest_anchor_step("actions/cache/save@v4", false, false, &scoped_b, "1.2.3"),
            "key",
        );
        let legacy_prefix = format!(
            "{}-",
            value(
                &anchor_cache_step("actions/cache/restore@v4", "Restore", &unscoped, "1.2.3",),
                "key"
            )
        );

        assert!(saved_key.contains(&format!("scope{signature}-")));
        assert!(saved_key.starts_with(&restore_prefix));
        assert!(!other_key.starts_with(&restore_prefix));
        assert!(!saved_key.starts_with(&legacy_prefix));
        assert!(
            value(
                &newest_anchor_step("actions/cache/save@v4", false, true, &scoped_a, "1.2.3"),
                "key"
            )
            .ends_with("-${{ github.run_id }}-${{ github.run_attempt }}-${{ github.job }}")
        );
        assert!(
            value(
                &newest_anchor_step("actions/cache/save@v4", false, false, &scoped_a, "1.2.3"),
                "key"
            )
            .ends_with("-${{ github.run_id }}-${{ github.job }}")
        );
    }
}
