// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Output;

use serde_json::{Value, json};
use velnor_release::ReleaseTarget;

use super::cli_server::{
    GH_VERSION, Reply, Routes, Run, TOKEN, add_raw, contents, exists, release_json, start, text,
};
use super::preview_selection::{
    COMMIT_ID, PREVIEW_COMMIT, PREVIEW_TAG, VERSION_ID, preview_toml, preview_widget,
};
use super::world::{RENDER_ORDER, World, sha256_hex};

fn reply_bytes(body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        body: body.into(),
        link_next: false,
    }
}

fn add_preview_routes(routes: &mut Routes, world: &World, branch: &str, annotated_tag: bool) {
    let source = world.formula.source.to_string();
    let release = release_json(world);
    routes.insert(
        format!("/repos/{source}"),
        reply_bytes(json!({"id": 1, "default_branch": branch}).to_string()),
    );
    routes.insert(
        format!("/repos/{source}/releases?per_page=100&page=1"),
        reply_bytes(Value::Array(vec![release.clone()]).to_string()),
    );
    routes.insert(
        format!("/repos/{source}/releases/tags/{}", world.tag),
        reply_bytes(release.to_string()),
    );
    if annotated_tag {
        let tag_obj = "9999999999999999999999999999999999999999";
        routes.insert(
            format!("/repos/{source}/git/ref/tags/{}", world.tag),
            reply_bytes(json!({"object": {"type": "tag", "sha": tag_obj}}).to_string()),
        );
        routes.insert(
            format!("/repos/{source}/git/tags/{tag_obj}"),
            reply_bytes(json!({"object": {"type": "commit", "sha": PREVIEW_COMMIT}}).to_string()),
        );
    } else {
        routes.insert(
            format!("/repos/{source}/git/ref/tags/{}", world.tag),
            reply_bytes(json!({"object": {"type": "commit", "sha": PREVIEW_COMMIT}}).to_string()),
        );
    }
    for (id, bytes) in &world.bodies {
        routes.insert(
            format!("/repos/{source}/releases/assets/{id}"),
            reply_bytes(bytes.clone()),
        );
    }
    for (path, body) in &world.files {
        routes.insert(
            format!("/repos/{source}/contents/{path}?ref={PREVIEW_COMMIT}"),
            reply_bytes(contents(body)),
        );
    }
}

fn preview_expected(world: &World) -> String {
    let mut text =
        super::world::formula_text("widget-preview").replace("acme/tools", "tailrocks/tap");
    for (target, letter) in RENDER_ORDER.into_iter().zip(["a", "b", "c", "d"]) {
        let actual = sha256_hex(&world.bodies[&world.id_of(target)]);
        text = text.replace(&letter.repeat(64), &actual);
    }
    text
}

fn run_widget_preview(
    name: &str,
    world: &World,
    branch: &str,
    annotated: bool,
    extra: &[&str],
) -> (Output, Run) {
    let mut routes = Routes::new();
    add_preview_routes(&mut routes, world, branch, annotated);
    let server = start(routes);
    let run = Run::new(name, &preview_toml(true));
    run.configure_shim("", &format!("refs/heads/{branch}"), PREVIEW_COMMIT);
    let cand = run.candidate.to_string_lossy().into_owned();
    let mut args = vec!["--candidate-dir", &cand, "--formula", "widget-preview"];
    args.extend_from_slice(extra);
    let output = run
        .command(&server, &args)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    (output, run)
}

#[test]
fn preview_cli_verifies_the_commit_and_default_branch() {
    let world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let (output, run) = run_widget_preview("preview-cli", &world, "trunk", true, &[]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "widget-preview: 0.7.0-preview.12+abcdef0\n"
    );
    assert_eq!(run.outputs(), "any_changed=true\n");
    assert_eq!(
        run.candidate_formula("widget-preview"),
        Some(preview_expected(&world))
    );

    let calls = run.shim_calls();
    assert_eq!(calls.len(), 7);
    let gh = format!("gh@{GH_VERSION}");
    let expected_names = [
        "VERSION".to_owned(),
        "COMMIT".to_owned(),
        "SHA256SUMS".to_owned(),
        world.name_of(ReleaseTarget::MacosArm64),
        world.name_of(ReleaseTarget::MacosX64),
        world.name_of(ReleaseTarget::LinuxArm64),
        world.name_of(ReleaseTarget::LinuxX64),
    ];
    for (call, file) in calls.iter().zip(expected_names.iter()) {
        assert_eq!(
            call.args[..9],
            [
                "--no-config",
                "--no-env",
                "--no-hooks",
                "exec",
                &gh,
                "--",
                "gh",
                "attestation",
                "verify"
            ]
        );
        assert_eq!(
            Path::new(&call.args[9])
                .file_name()
                .and_then(|n| n.to_str()),
            Some(file.as_str())
        );
        assert_eq!(
            call.args[10..],
            [
                "--repo",
                "acme/widget",
                "--signer-workflow",
                "acme/widget/.github/workflows/preview.yml",
                "--source-ref",
                "refs/heads/trunk",
                "--source-digest",
                PREVIEW_COMMIT,
                "--signer-digest",
                PREVIEW_COMMIT,
                "--deny-self-hosted-runners",
            ]
        );
        assert_eq!(call.gh_token, TOKEN);
        assert_eq!(call.github_token, "unset");
        assert!(call.args.iter().all(|a| !a.contains(TOKEN)));
    }
}

#[test]
fn cli_preview_missing_version_schedule() {
    let mut world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    world.release.assets.retain(|asset| asset.name != "VERSION");
    let (out, run) = run_widget_preview("preview-sched-miss", &world, "main", false, &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        format!("skip widget-preview {PREVIEW_TAG}: missing VERSION\n")
    );
    assert_eq!(run.outputs(), "any_changed=false\n");
    assert!(!exists(&run.candidate));
}

#[test]
fn cli_preview_missing_version_dispatch() {
    let mut world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    world.release.assets.retain(|asset| asset.name != "VERSION");
    let (out, run) = run_widget_preview(
        "preview-disp-miss",
        &world,
        "main",
        false,
        &["--tag", PREVIEW_TAG],
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("has no asset named VERSION"));
    assert!(!exists(&run.candidate));
}

#[test]
fn cli_preview_legacy_and_eligible() {
    let eligible = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let mut legacy = eligible.clone();
    let legacy_tag = format!("preview-{}", "1".repeat(40));
    legacy.tag = legacy_tag.clone();
    legacy.release.tag_name = legacy_tag.clone();
    legacy.release.assets.retain(|a| a.name != "VERSION");

    let mut routes = Routes::new();
    add_preview_routes(&mut routes, &eligible, "main", false);
    let list_json = Value::Array(vec![release_json(&legacy), release_json(&eligible)]).to_string();
    add_raw(
        &mut routes,
        "/repos/acme/widget/releases?per_page=100&page=1",
        &list_json,
        false,
    );
    let server = start(routes);
    let run = Run::new("preview-legacy-and-eligible", &preview_toml(true));
    run.configure_shim("", "refs/heads/main", PREVIEW_COMMIT);
    let output = run
        .command(
            &server,
            &[
                "--candidate-dir",
                &run.candidate.to_string_lossy(),
                "--formula",
                "widget-preview",
            ],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!(
            "skip widget-preview {legacy_tag}: missing VERSION\nwidget-preview: 0.7.0-preview.12+abcdef0\n"
        )
    );
    assert_eq!(run.outputs(), "any_changed=true\n");
    assert_eq!(
        run.candidate_formula("widget-preview"),
        Some(preview_expected(&eligible))
    );
}

#[test]
fn cli_preview_enforces_asset_size_limits_and_escapes_multiline_title() {
    let mut ok_ver_len = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    ok_ver_len.bodies.insert(VERSION_ID, vec![b'1'; 128]);
    let (out_ok_ver, run_ok_ver) =
        run_widget_preview("exact-ver-128", &ok_ver_len, "main", false, &[]);
    assert_eq!(out_ok_ver.status.code(), Some(1), "{}", text(&out_ok_ver));
    assert_eq!(run_ok_ver.shim_calls().len(), 1);

    let mut over_ver = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    over_ver.bodies.insert(VERSION_ID, vec![b'x'; 129]);
    let (out1, run1) = run_widget_preview("over-ver", &over_ver, "main", false, &[]);
    assert_eq!(out1.status.code(), Some(1), "{}", text(&out1));
    assert!(!exists(&run1.candidate));
    assert_eq!(run1.shim_calls().len(), 0);

    let mut ok_commit_len = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    ok_commit_len.bodies.insert(COMMIT_ID, vec![b'a'; 64]);
    let (out_ok_commit, run_ok_commit) =
        run_widget_preview("exact-commit-64", &ok_commit_len, "main", false, &[]);
    assert_eq!(
        out_ok_commit.status.code(),
        Some(1),
        "{}",
        text(&out_ok_commit)
    );
    assert_eq!(run_ok_commit.shim_calls().len(), 2);

    let mut over_commit = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    over_commit.bodies.insert(COMMIT_ID, vec![b'a'; 65]);
    let (out2, run2) = run_widget_preview("over-commit", &over_commit, "main", false, &[]);
    assert_eq!(out2.status.code(), Some(1), "{}", text(&out2));
    assert!(!exists(&run2.candidate));
    assert_eq!(run2.shim_calls().len(), 1);

    let mut bad_title = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    bad_title.release.name = Some("0.7.0-preview.12+abcdef0\nforged".to_owned());
    let (out3, run3) = run_widget_preview("bad-title", &bad_title, "main", false, &[]);
    assert_eq!(out3.status.code(), Some(1), "{}", text(&out3));
    assert!(!exists(&run3.candidate));
    let diag = String::from_utf8_lossy(&out3.stderr);
    assert!(!diag.trim_end().contains('\n'), "{diag}");
    assert!(
        diag.contains("0.7.0-preview.12+abcdef0%250Aforged"),
        "{diag}"
    );
}

#[test]
fn cli_preview_annotated_tag_peeling_refuses_wrong_commit_and_missing_ref() {
    let world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let mut wrong_routes = Routes::new();
    add_preview_routes(&mut wrong_routes, &world, "main", true);
    let tag_obj = "9999999999999999999999999999999999999999";
    let wrong_commit = "8888888888888888888888888888888888888888";
    wrong_routes.insert(
        format!("/repos/acme/widget/git/tags/{tag_obj}"),
        reply_bytes(json!({"object": {"type": "commit", "sha": wrong_commit}}).to_string()),
    );
    let wrong_server = start(wrong_routes);
    let wrong_run = Run::new("preview-peel-wrong", &preview_toml(true));
    wrong_run.configure_shim("", "refs/heads/main", PREVIEW_COMMIT);
    let out_wrong = wrong_run.go(
        &wrong_server,
        &[
            "--candidate-dir",
            &wrong_run.candidate.to_string_lossy(),
            "--formula",
            "widget-preview",
        ],
    );
    assert_eq!(out_wrong.status.code(), Some(1), "{}", text(&out_wrong));
    let wrong_msg = text(&out_wrong);
    assert!(wrong_msg.contains(wrong_commit), "{wrong_msg}");
    assert!(!exists(&wrong_run.candidate));

    let mut missing_routes = Routes::new();
    add_preview_routes(&mut missing_routes, &world, "main", true);
    missing_routes.remove(&format!("/repos/acme/widget/git/ref/tags/{}", world.tag));
    let missing_server = start(missing_routes);
    let missing_run = Run::new("preview-peel-missing", &preview_toml(true));
    missing_run.configure_shim("", "refs/heads/main", PREVIEW_COMMIT);
    let out_missing = missing_run.go(
        &missing_server,
        &[
            "--candidate-dir",
            &missing_run.candidate.to_string_lossy(),
            "--formula",
            "widget-preview",
        ],
    );
    assert_eq!(out_missing.status.code(), Some(1), "{}", text(&out_missing));
    assert!(!exists(&missing_run.candidate));
}
