// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use velnor_ci::homebrew_verify::{DetectKind, DetectRow};
use velnor_release::parse_config;

use super::fixture::{add_blob, symlink};
use crate::homebrew_update::world::{TASKROCK_IDENTITY, document, platforms};
use crate::support::fresh_dir;

mod fixture;
mod zip_verify;

use fixture::{CASK_PEER, CASK_WIDGET, CaskVerifyHarness, cask_doc, dmg, render_for_cask};

#[test]
fn cli_verifies_cask_stages_peers_emits_outputs_and_detect_record() {
    let toml = cask_doc(CASK_PEER);
    let (h, widget_cask, payload) = CaskVerifyHarness::new("happy", &toml, "v1.2.3", "1.2.3");
    let casks = parse_config(&toml)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .casks;
    let peer_rb = render_for_cask(&casks[1], "v1.0.0", "1.0.0", &dmg(1024));
    let new_widget_rb = render_for_cask(&widget_cask, "v1.2.3", "1.2.3", &payload);

    let (event, _) = h.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &toml),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget-beta.rb", &peer_rb),
        ],
        |repo| repo.write("Casks/widget.rb", &new_widget_rb),
        "velnor/cask/widget",
    );
    let out = h.run_verify(&event, "", "widget,widget-beta");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let outputs = h.outputs();
    assert!(outputs.contains("cask-widget=changed\n"), "{outputs}");
    assert!(!outputs.contains("formula-widget=changed"), "{outputs}");
    assert!(outputs.contains("tap=acme/tools\n"), "{outputs}");

    let staged_widget = h.staged_tap().join("Casks/widget.rb");
    let staged_peer = h.staged_tap().join("Casks/widget-beta.rb");
    assert_eq!(
        fs::read_to_string(&staged_widget).unwrap_or_else(|e| unreachable!("{e}")),
        new_widget_rb
    );
    assert_eq!(
        fs::read_to_string(&staged_peer).unwrap_or_else(|e| unreachable!("{e}")),
        peer_rb
    );
    assert_eq!(
        fs::metadata(&staged_widget)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .permissions()
            .mode()
            & 0o777,
        0o644
    );

    let record_json = fs::read_to_string(h.record_path()).unwrap_or_else(|e| unreachable!("{e}"));
    let rows: Vec<DetectRow> =
        serde_json::from_str(&record_json).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, DetectKind::Cask);
    assert_eq!(rows[0].formula, "widget");
    assert_eq!(rows[0].asset, "widget-1.2.3-arm64.dmg");
    assert_eq!(rows[0].expected, "1.2.3");
}

#[test]
fn cli_enforces_independent_gates_for_shared_token_co_change_deletion_tamper_and_downgrade() {
    let shared_toml = format!(
        "{}\n{}",
        document(
            &TASKROCK_IDENTITY.replace("taskrock", "widget"),
            &platforms("widget")
        ),
        CASK_WIDGET
    );
    let (h, cask, payload) = CaskVerifyHarness::new("shared-gate", &shared_toml, "v1.2.3", "1.2.3");
    let older_rb = render_for_cask(&cask, "v1.2.0", "1.2.0", &payload);
    let newer_rb = render_for_cask(&cask, "v1.2.3", "1.2.3", &payload);

    let (ev_ungated, _) = h.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &shared_toml),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &older_rb),
        ],
        |repo| repo.write("Casks/widget.rb", &newer_rb),
        "topic",
    );
    let ungated = h.run_verify(&ev_ungated, "widget", "");
    assert_eq!(ungated.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&ungated.stderr).contains("cask widget has no generated gate"),
        "{}",
        String::from_utf8_lossy(&ungated.stderr)
    );
    assert!(!h.staged_tap().exists());

    let (h_tamper, _, _) =
        CaskVerifyHarness::new("tamper", &cask_doc(CASK_WIDGET), "v1.2.3", "1.2.3");
    let tampered = newer_rb.replacen("Widget app", "Widget App", 1);
    let (ev_tamper, _) = h_tamper.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &cask_doc(CASK_WIDGET)),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &older_rb),
        ],
        |repo| repo.write("Casks/widget.rb", &tampered),
        "topic",
    );
    let tamper_out = h_tamper.run_verify(&ev_tamper, "", "widget");
    assert_eq!(tamper_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&tamper_out.stderr).contains("differs"),
        "{}",
        String::from_utf8_lossy(&tamper_out.stderr)
    );

    let (h_del, _, _) = CaskVerifyHarness::new("delete", &cask_doc(CASK_WIDGET), "v1.2.3", "1.2.3");
    let (ev_del, _) = h_del.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &cask_doc(CASK_WIDGET)),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &newer_rb),
        ],
        |repo| repo.git(&["rm", "--quiet", "--force", "Casks/widget.rb"]),
        "topic",
    );
    let del_out = h_del.run_verify(&ev_del, "", "widget");
    assert_eq!(del_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&del_out.stderr).contains("cannot be deleted"),
        "{}",
        String::from_utf8_lossy(&del_out.stderr)
    );

    let (h_co, _, _) =
        CaskVerifyHarness::new("cochange", &cask_doc(CASK_WIDGET), "v1.2.3", "1.2.3");
    let (ev_co, _) = h_co.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &cask_doc(CASK_WIDGET)),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &older_rb),
        ],
        |repo| {
            repo.write("Casks/widget.rb", &newer_rb);
            repo.write("README.md", "ok\n");
            repo.write(".github/workflows/ci.yml", "name: ci\n");
        },
        "topic",
    );
    let co_out = h_co.run_verify(&ev_co, "", "widget");
    assert_eq!(co_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&co_out.stderr).contains("changes together with the cask widget"),
        "{}",
        String::from_utf8_lossy(&co_out.stderr)
    );
}

#[test]
fn cli_refuses_downgrade_on_cask_pr() {
    let (h_down, cask, payload) =
        CaskVerifyHarness::new("downgrade", &cask_doc(CASK_WIDGET), "v1.2.3", "1.2.3");
    let newer_rb = render_for_cask(&cask, "v1.2.3", "1.2.3", &payload);
    let even_newer_rb = render_for_cask(&cask, "v2.0.0", "2.0.0", &payload);
    let (ev_down, _) = h_down.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &cask_doc(CASK_WIDGET)),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &even_newer_rb),
        ],
        |repo| repo.write("Casks/widget.rb", &newer_rb),
        "topic",
    );
    let down_out = h_down.run_verify(&ev_down, "", "widget");
    assert_eq!(down_out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&down_out.stderr).contains("refusing to move cask widget"),
        "{}",
        String::from_utf8_lossy(&down_out.stderr)
    );
}

#[test]
fn cli_refuses_symlinks_gitlinks_case_collisions_and_nested_cask_paths() {
    let toml = cask_doc(CASK_PEER);
    let (h_sym, cask, payload) = CaskVerifyHarness::new("sym", &toml, "v1.2.3", "1.2.3");
    let older_rb = render_for_cask(&cask, "v1.2.0", "1.2.0", &payload);
    let newer_rb = render_for_cask(&cask, "v1.2.3", "1.2.3", &payload);
    let (ev_sym, _) = h_sym.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &toml),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &older_rb),
        ],
        |repo| {
            repo.write("Casks/widget.rb", &newer_rb);
            symlink(repo, "widget.rb", "Casks/widget-beta.rb");
        },
        "topic",
    );
    let sym_out = h_sym.run_verify(&ev_sym, "", "widget,widget-beta");
    assert_eq!(sym_out.status.code(), Some(1));

    let (h_link, _, _) = CaskVerifyHarness::new("gitlink", &toml, "v1.2.3", "1.2.3");
    let (ev_link, _) = h_link.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &toml),
            (".github/workflows/formula-check.yml", "name: check\n"),
            ("Casks/widget.rb", &older_rb),
        ],
        |repo| {
            repo.write("Casks/widget.rb", &newer_rb);
            super::fixture::gitlink(repo, "Casks/widget-beta.rb");
        },
        "topic",
    );
    let link_out = h_link.run_verify(&ev_link, "", "widget,widget-beta");
    assert_eq!(link_out.status.code(), Some(1));

    let (h_case, _, _) = CaskVerifyHarness::new("case", &cask_doc(CASK_WIDGET), "v1.2.3", "1.2.3");
    let (ev_case, _) = h_case.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &cask_doc(CASK_WIDGET)),
            (".github/workflows/formula-check.yml", "name: check\n"),
        ],
        |repo| {
            repo.write("Casks/widget.rb", &newer_rb);
            add_blob(repo, "casks/widget.rb", &newer_rb);
        },
        "topic",
    );
    let case_out = h_case.run_verify(&ev_case, "", "widget");
    assert_eq!(case_out.status.code(), Some(1));

    let (h_nest, _, _) =
        CaskVerifyHarness::new("nested", &cask_doc(CASK_WIDGET), "v1.2.3", "1.2.3");
    let (ev_nest, _) = h_nest.write_base_and_merge(
        &[
            (".velnor/homebrew.toml", &cask_doc(CASK_WIDGET)),
            (".github/workflows/formula-check.yml", "name: check\n"),
        ],
        |repo| repo.write("Casks/sub/widget.rb", &newer_rb),
        "topic",
    );
    let nest_out = h_nest.run_verify(&ev_nest, "", "widget");
    assert_eq!(nest_out.status.code(), Some(1));
}

#[test]
fn check_detected_versions_handles_cask_rows_without_brew_install_cask() {
    let record_dir = fresh_dir("velnor-ci-cask-detect", "detect");
    let bin = record_dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap_or_else(|e| unreachable!("{e}"));
    let log = record_dir.path().join("brew.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nprintf '1.2.3\\n'\n",
        log.display()
    );
    let brew = bin.join("brew");
    fs::write(&brew, script).unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&brew, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));

    let record_file = record_dir.path().join("detect.json");
    let payload = serde_json::json!([{
        "kind": "cask",
        "formula": "widget",
        "asset": "widget-1.2.3-arm64.dmg",
        "url": "https://github.com/acme/widget/releases/download/v1.2.3/widget-1.2.3-arm64.dmg",
        "tag": null,
        "expected": "1.2.3",
    }]);
    fs::write(&record_file, payload.to_string()).unwrap_or_else(|e| unreachable!("{e}"));

    let out = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["homebrew", "check-detected-versions", "--record"])
        .arg(&record_file)
        .env_clear()
        .env("PATH", &bin)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let invoked = fs::read_to_string(&log).unwrap_or_default();
    assert!(invoked.contains("ruby -e "), "{invoked}");
    assert!(!invoked.contains("install"), "{invoked}");
    assert!(!invoked.contains("--cask"), "{invoked}");
}
