// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;
use std::sync::PoisonError;

use super::harness::{BOT_EMAIL, BOT_LOGIN, ProposeHarness, TAP_REPO};
use super::server::PullRecord;
use crate::homebrew_update::preview_selection::preview_toml;
use crate::homebrew_update::world::formula_text;

fn preview_formula(version: &str, commit: &str) -> String {
    let prefix = &commit[..7];
    formula_text("widget-preview")
        .replace("acme/tools", "tailrocks/tap")
        .replace("0.7.0-preview.12+abcdef0", &format!("{version}+{prefix}"))
        .replace(
            "preview-abcdef0123456789abcdef0123456789abcdef01",
            &format!("preview-{commit}"),
        )
}

fn setup_preview_tap(harness: &ProposeHarness, base_formula: Option<&str>) {
    harness
        .checkout
        .write(".velnor/homebrew.toml", &preview_toml(true));
    if let Some(text) = base_formula {
        harness.checkout.write("Formula/widget-preview.rb", text);
    }
    harness.checkout.commit();
    harness.checkout.git(&[
        "push",
        "--quiet",
        "-f",
        &harness.bare_repo.to_string_lossy(),
        "main",
    ]);
}

#[test]
fn preview_proposal_writes_version_title_and_message() {
    let harness = ProposeHarness::new("preview-title");
    setup_preview_tap(&harness, None);
    let commit = "abcdef0123456789abcdef0123456789abcdef01";
    let candidate = preview_formula("0.7.0-preview.12", commit);
    harness.write_candidate("widget-preview", &candidate);

    let out = harness.run();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ref_sha = harness
        .bare_ref("refs/heads/velnor/formula/widget-preview")
        .unwrap_or_else(|| unreachable!("remote ref"));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout.trim(),
        format!(
            "widget-preview: proposed 0.7.0-preview.12+abcdef0 in https://github.example.test/{TAP_REPO}/pull/10 at {ref_sha}"
        )
    );

    let show = Command::new("git")
        .arg(format!("--git-dir={}", harness.bare_repo.display()))
        .args(["show", "-s", "--format=%s", &ref_sha])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        String::from_utf8_lossy(&show.stdout).trim(),
        "widget-preview 0.7.0-preview.12+abcdef0"
    );

    let state = harness
        .server
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(
        state.pulls[0].title,
        "widget-preview 0.7.0-preview.12+abcdef0"
    );
}

fn open_pull_record(sha: &str) -> PullRecord {
    PullRecord {
        number: 11,
        id: "PR_11".to_owned(),
        title: "widget-preview 0.7.0-preview.10+aaaaaaa".to_owned(),
        body: Some(
            "Source release: https://github.com/acme/widget/releases/tag/preview-aaaaaaa"
                .to_owned(),
        ),
        user_login: BOT_LOGIN.to_owned(),
        head_ref: "velnor/formula/widget-preview".to_owned(),
        head_sha: sha.to_owned(),
        head_repo: TAP_REPO.to_owned(),
        base_ref: "main".to_owned(),
        merge_state_status: "CLEAN".to_owned(),
        auto_merge: None,
    }
}

#[test]
fn ordering_contract() {
    let c8 = "8888888123456789abcdef0123456789abcdef01";
    let c9 = "9999999123456789abcdef0123456789abcdef01";
    let c10 = "aaaaaaa123456789abcdef0123456789abcdef01";
    let c99 = "bbbbbbb123456789abcdef0123456789abcdef01";
    let cnext = "ccccccc123456789abcdef0123456789abcdef01";
    let c10_other = "ddddddd123456789abcdef0123456789abcdef01";

    let f8 = preview_formula("0.7.0-preview.8", c8);
    let f9 = preview_formula("0.7.0-preview.9", c9);
    let f10 = preview_formula("0.7.0-preview.10", c10);
    let f10_other = preview_formula("0.7.0-preview.10", c10_other);
    let f99 = preview_formula("0.7.0-preview.99", c99);
    let fnext = preview_formula("0.8.0-preview.1", cnext);

    let late = ProposeHarness::new("preview-late-vs-open");
    setup_preview_tap(&late, Some(&f8));
    let proposal_sha = late.seed_remote_commit_as(
        "refs/heads/velnor/formula/widget-preview",
        &[("Formula/widget-preview.rb", &f10)],
        &format!(
            "widget-preview 0.7.0-preview.10+aaaaaaa\n\nSigned-off-by: {BOT_LOGIN} <{BOT_EMAIL}>\n"
        ),
        BOT_LOGIN,
        BOT_EMAIL,
    );
    late.server
        .state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pulls
        .push(open_pull_record(&proposal_sha));
    late.write_candidate("widget-preview", &f9);
    let late_out = late.run();
    assert_eq!(late_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&late_out.stderr)
            .contains("a newer or different widget-preview is already proposed or merged")
    );

    let raced = ProposeHarness::new("preview-tip-advanced");
    setup_preview_tap(&raced, Some(&f8));
    raced.seed_remote_commit_as(
        "refs/heads/main",
        &[("Formula/widget-preview.rb", &f10)],
        "merge higher preview",
        "maintainer",
        "maintainer@example.test",
    );
    raced.write_candidate("widget-preview", &f9);
    let raced_out = raced.run();
    assert!(
        raced_out.status.success(),
        "{}",
        String::from_utf8_lossy(&raced_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&raced_out.stdout),
        format!(
            "skip widget-preview preview-{c9}: the tap already serves 0.7.0-preview.10+aaaaaaa\n"
        )
    );
    assert_eq!(
        raced.bare_ref("refs/heads/velnor/formula/widget-preview"),
        None
    );
    assert!(
        raced
            .server
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .requests
            .iter()
            .all(|req| !req.path.ends_with("/pulls"))
    );

    let same_key = ProposeHarness::new("preview-same-key-diff");
    setup_preview_tap(&same_key, Some(&f10));
    same_key.write_candidate("widget-preview", &f10_other);
    assert_eq!(same_key.run().status.code(), Some(1));

    let cross_base = ProposeHarness::new("preview-cross-base");
    setup_preview_tap(&cross_base, Some(&f99));
    cross_base.write_candidate("widget-preview", &fnext);
    assert!(cross_base.run().status.success());

    let sentinel = "class WidgetPreview < Formula\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.tar.gz\"\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    let over_sentinel = ProposeHarness::new("preview-over-sentinel");
    setup_preview_tap(&over_sentinel, Some(sentinel));
    over_sentinel.write_candidate("widget-preview", &f9);
    assert!(over_sentinel.run().status.success());
}
