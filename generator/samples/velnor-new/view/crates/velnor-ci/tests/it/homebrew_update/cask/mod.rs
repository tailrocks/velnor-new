// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use velnor_ci::homebrew::{Limits, Outcome, UpdateError, UpdateMode, update_cask};
use velnor_release::HomebrewKind;
use velnor_release::homebrew::Existing;

use super::cli_server::{
    DEFAULT_ATTESTED_REF, Reply, Routes, Run, add_raw, add_world, contents, start,
};
use super::fakes::FakeVerifier;
use super::world::{COMMIT, TASKROCK_IDENTITY, World, document, platforms};

mod archives;
mod bundle_signature;
mod plist_and_dmg;
mod spaces;
mod world;
mod zip_hardening;
mod zip_permissions;

use world::CaskWorld;

const WIDGET_CASK: &str = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-{{ version }}-arm64.zip\"\nmacos-x64 = \"widget-{{ version }}-x86_64.dmg\"\n";

pub(super) fn cask_toml(block: &str) -> String {
    format!("schema = 1\nbot_app = \"acme-tap-bot\"\n\n{block}")
}

fn add_cask_world(routes: &mut Routes, world: &CaskWorld) {
    let source = world.cask.source.to_string();
    let release_json = serde_json::json!({
        "tag_name": world.tag,
        "name": world.release.name,
        "draft": world.release.draft,
        "prerelease": world.release.prerelease,
        "assets": world.release.assets.iter().map(|asset| serde_json::json!({
            "id": asset.id,
            "name": asset.name,
        })).collect::<Vec<_>>(),
    });
    let reply = |body: String| Reply {
        body: body.into_bytes(),
        link_next: false,
    };
    routes.insert(
        format!("/repos/{source}"),
        reply(serde_json::json!({"id": 1, "default_branch": world.default_branch}).to_string()),
    );
    routes.insert(
        format!("/repos/{source}/releases?per_page=100&page=1"),
        reply(serde_json::Value::Array(vec![release_json.clone()]).to_string()),
    );
    routes.insert(
        format!("/repos/{source}/releases/tags/{}", world.tag),
        reply(release_json.to_string()),
    );
    routes.insert(
        format!("/repos/{source}/git/ref/tags/{}", world.tag),
        reply(serde_json::json!({"object": {"type": "commit", "sha": world.commit}}).to_string()),
    );
    for (id, bytes) in &world.bodies {
        routes.insert(
            format!("/repos/{source}/releases/assets/{id}"),
            Reply {
                body: bytes.clone(),
                link_next: false,
            },
        );
    }
    for (path, text) in &world.files {
        add_raw(
            routes,
            &format!("/repos/{source}/contents/{path}?ref={}", world.commit),
            &contents(text),
            false,
        );
    }
}

#[test]
fn cli_updates_single_cask_all_targets_and_is_idempotent_without_fetching_cargo_toml() {
    let mixed_config = format!(
        "{}\n{WIDGET_CASK}",
        document(TASKROCK_IDENTITY, &platforms("taskrock"))
    );
    let taskrock = World::taskrock();
    let cask_world = CaskWorld::stable(&cask_toml(WIDGET_CASK), "v1.2.3", "1.2.3", false);
    let mut routes = Routes::new();
    add_world(&mut routes, &taskrock);
    add_cask_world(&mut routes, &cask_world);
    let server = start(routes);

    let run_cask = Run::new("single-cask", &mixed_config);
    let single_out = run_cask
        .command(
            &server,
            &[
                "--cask",
                "widget",
                "--tag",
                "v1.2.3",
                "--candidate-dir",
                &run_cask.candidate.to_string_lossy(),
            ],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(
        single_out.status.success(),
        "{}",
        String::from_utf8_lossy(&single_out.stderr)
    );
    assert!(run_cask.candidate.join("Casks/widget.rb").exists());
    assert!(!run_cask.candidate.join("Formula").exists());
    assert!(!run_cask.checkout.join("Casks/widget.rb").exists());
    assert_eq!(server.contents_requests(), [] as [String; 0]);
    assert_eq!(run_cask.outputs(), "any_changed=true\n");

    let run_all = Run::new("all-targets", &mixed_config);
    let all_out = run_all
        .command(
            &server,
            &["--candidate-dir", &run_all.candidate.to_string_lossy()],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(
        all_out.status.success(),
        "{}",
        String::from_utf8_lossy(&all_out.stderr)
    );
    let formula_rb = fs::read_to_string(run_all.candidate.join("Formula/taskrock.rb"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let cask_rb = fs::read_to_string(run_all.candidate.join("Casks/widget.rb"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(run_all.outputs(), "any_changed=true\n");

    let run_rerun = Run::new("cask-rerun", &cask_toml(WIDGET_CASK));
    fs::create_dir_all(run_rerun.checkout.join("Casks")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(run_rerun.checkout.join("Casks/widget.rb"), &cask_rb)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let _ = formula_rb;
    let rerun_out = run_rerun
        .command(
            &server,
            &["--candidate-dir", &run_rerun.candidate.to_string_lossy()],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(rerun_out.status.success());
    assert!(!run_rerun.candidate.exists());
    assert_eq!(run_rerun.outputs(), "any_changed=false\n");
}

#[test]
fn cli_refuses_conflicting_flags_and_fetches_manifest_only_when_needed() {
    let run = Run::new("flags", &cask_toml(WIDGET_CASK));
    let server = start(Routes::new());
    let conflict = run
        .command(&server, &["--formula", "widget", "--cask", "widget"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(conflict.status.code(), Some(2));
    assert_eq!(server.requests(), [] as [String; 0]);

    let manifest_block = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.dmg\"\n";
    let world = CaskWorld::stable(&cask_toml(manifest_block), "v1.2.3", "1.2.3", false);
    let mut routes = Routes::new();
    add_cask_world(&mut routes, &world);
    let manifest_server = start(routes);
    let manifest_run = Run::new("manifest-cask", &cask_toml(manifest_block));
    let out = manifest_run
        .command(
            &manifest_server,
            &[
                "--cask",
                "widget",
                "--candidate-dir",
                &manifest_run.candidate.to_string_lossy(),
            ],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = fs::read_to_string(manifest_run.candidate.join("Casks/widget.rb"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(text.contains("Widget from manifest"));
    assert!(
        manifest_server
            .contents_requests()
            .iter()
            .any(|path| path.contains("Cargo.toml"))
    );
    let _ = DEFAULT_ATTESTED_REF;
}

#[test]
fn preview_cask_verifies_default_branch_version_and_commit_assets() {
    let block = "[[cask]]\nname = \"widget-preview\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{ commit }}\"\nchannel = \"preview\"\napp = \"Widget.app\"\ndesc = \"Preview app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let tag = format!("preview-{COMMIT}");
    let world = CaskWorld::stable(&cask_toml(block), &tag, "0.4.0-preview.2+0123456", true);
    let verifier = FakeVerifier::default();
    let report = world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(report.outcome, Outcome::Updated(_)));
    let refs: Vec<String> = verifier
        .seen
        .borrow()
        .iter()
        .map(|v| v.source_ref.clone())
        .collect();
    assert_ne!(refs, [] as [String; 0]);
    assert!(refs.iter().all(|r| r == "refs/heads/main"));

    let mut wrong_ref = world;
    wrong_ref.default_branch = "develop".to_owned();
    let dispatch = wrong_ref.run(
        UpdateMode::Dispatch(&tag),
        &Existing::Absent,
        &verifier,
        &Limits::RELEASE,
    );
    assert!(dispatch.is_ok());
    assert!(
        verifier
            .seen
            .borrow()
            .iter()
            .any(|v| v.source_ref == "refs/heads/develop")
    );
}

#[test]
fn cask_update_asset_refusals_report_cask_kind_in_display_messages() {
    let dup = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-{{ version }}.dmg\"\nmacos-x64 = \"widget-1.0.0.dmg\"\n";
    let dup_err = CaskWorld::stable(&cask_toml(dup), "v1.0.0", "1.0.0", false)
        .run(
            UpdateMode::Dispatch("v1.0.0"),
            &Existing::Absent,
            &FakeVerifier::default(),
            &Limits::RELEASE,
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected DuplicateExpandedAsset"));
    assert!(matches!(
        dup_err,
        UpdateError::DuplicateExpandedAsset {
            kind: HomebrewKind::Cask,
            ..
        }
    ));
    let dup_msg = dup_err.to_string();
    assert!(
        dup_msg.contains("cask ") && !dup_msg.contains("formula "),
        "{dup_msg}"
    );

    let dated = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-2026-11-{{ version }}.dmg\"\n";
    let date_err = CaskWorld::stable(&cask_toml(dated), "v28.1.0", "28.1.0", false)
        .run(
            UpdateMode::Dispatch("v28.1.0"),
            &Existing::Absent,
            &FakeVerifier::default(),
            &Limits::RELEASE,
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected DateVersionAsset"));
    assert!(matches!(
        date_err,
        UpdateError::DateVersionAsset {
            kind: HomebrewKind::Cask,
            ..
        }
    ));
    let date_msg = date_err.to_string();
    assert!(
        date_msg.contains("cask ") && !date_msg.contains("formula "),
        "{date_msg}"
    );
}

#[test]
fn cask_update_tag_moved_refusals_report_cask_kind_in_display_messages() {
    let stable_moved = CaskWorld::stable(&cask_toml(WIDGET_CASK), "v1.2.3", "1.2.3", false);
    let mut stable_source = stable_moved.source();
    stable_source.commits = vec![COMMIT.to_owned(), "1".repeat(40)];
    let stable_err = update_cask(
        &stable_moved.cask,
        &stable_moved.tap,
        UpdateMode::Dispatch("v1.2.3"),
        &Existing::Absent,
        &stable_source,
        &FakeVerifier::default(),
        &Limits::RELEASE,
    )
    .err()
    .unwrap_or_else(|| unreachable!("expected stable TagMoved"));
    assert!(matches!(
        stable_err,
        UpdateError::TagMoved {
            kind: HomebrewKind::Cask,
            ..
        }
    ));
    let stable_msg = stable_err.to_string();
    assert!(
        stable_msg.contains("while the cask was rendered") && !stable_msg.contains("formula"),
        "{stable_msg}"
    );

    let preview_block = "[[cask]]\nname = \"widget-preview\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{ commit }}\"\nchannel = \"preview\"\napp = \"Widget.app\"\ndesc = \"Preview app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let tag = format!("preview-{COMMIT}");
    let preview_moved = CaskWorld::stable(
        &cask_toml(preview_block),
        &tag,
        "0.4.0-preview.2+0123456",
        true,
    );
    let mut preview_source = preview_moved.source();
    preview_source.commits = vec![COMMIT.to_owned(), "1".repeat(40)];
    let preview_err = update_cask(
        &preview_moved.cask,
        &preview_moved.tap,
        UpdateMode::Dispatch(&tag),
        &Existing::Absent,
        &preview_source,
        &FakeVerifier::default(),
        &Limits::RELEASE,
    )
    .err()
    .unwrap_or_else(|| unreachable!("expected preview TagMoved"));
    assert!(matches!(
        preview_err,
        UpdateError::TagMoved {
            kind: HomebrewKind::Cask,
            ..
        }
    ));
    let preview_msg = preview_err.to_string();
    assert!(
        preview_msg.contains("while the cask was rendered") && !preview_msg.contains("formula"),
        "{preview_msg}"
    );
}
