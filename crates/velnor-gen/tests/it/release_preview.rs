// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write;
use std::process::Command;

use serde_json::Value;
use velnor_gen::expected_files;
use velnor_model::{
    PREVIEW_WORKFLOW_PATH, PackageName, RELEASE_CONFIG_PATH, RELEASE_WORKFLOW_PATH, RepoPath,
    RepoView, RustPackage, Target, TargetKind, TargetName,
};
use velnor_render::MAX_RUN_CHARACTERS;
use velnor_rust::LOCK_PATH;
use velnor_test_support::gh_expr::{Value as ExprValue, evaluate};

use crate::release_fixture::{APP, LOCK, Root, release_view};
use crate::yaml_tree::{Node, document, parse};

mod macos_and_gates;
mod workflow;

type TestResult = Result<(), Box<dyn Error>>;

const BASE_TOML: &str =
    "family_tag = \"tools-v{{ version }}\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\n";
const PREFIX_48: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

pub(super) fn view_with(roots: &[Root], release_toml: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = release_view(roots, Some(release_toml))?;
    for root in roots {
        let plz_path = RepoPath::new(if root.dir == "." {
            "release-plz.toml".to_owned()
        } else {
            format!("{}/release-plz.toml", root.dir)
        })?;
        let text = String::from_utf8(view.files.get(&plz_path).cloned().unwrap_or_default())?;
        let updated = text.replacen(
            &format!("name = \"{}\"\n", root.package),
            &format!("name = \"{}\"\nrelease = false\n", root.package),
            1,
        );
        view.files.insert(plz_path, updated.into_bytes());
    }
    Ok(view)
}

pub(super) fn preview_files(
    view: &RepoView,
) -> Result<(String, Value, Node), Box<dyn Error>> {
    let mut files = expected_files(view)?;
    let text = files
        .remove(&PREVIEW_WORKFLOW_PATH)
        .ok_or("preview.yml was not rendered")?;
    let json = document(&text)?;
    let tree = parse(&text)?;
    Ok((text, json, tree))
}

pub(super) fn pin_helper(view: &mut RepoView, helper: &str) {
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
}

pub(super) fn read_text(view: &RepoView, path: &str) -> Result<String, Box<dyn Error>> {
    let bytes = view
        .files
        .get(&RepoPath::new(path)?)
        .ok_or_else(|| format!("missing {path}"))?;
    Ok(String::from_utf8(bytes.clone())?)
}

#[test]
fn workflow_concurrency_group_expression() -> TestResult {
    let view = view_with(&[APP], BASE_TOML)?;
    let (_, json, tree) = preview_files(&view)?;
    assert_eq!(tree.get("name").and_then(Node::text), Some("Preview"));
    let expected = "${{ github.event_name == 'push' && github.run_attempt == '1' && 'preview' || format('preview-run-{0}', github.run_id) }}";
    assert_eq!(
        tree.at(&["concurrency", "group"]).and_then(Node::text),
        Some(expected)
    );
    assert_eq!(json["concurrency"]["cancel-in-progress"], Value::Bool(true));
    let eval = |event: &str, attempt: &str, run_id: &str| {
        evaluate(expected, &|name| match name {
            "github.event_name" => Ok(ExprValue::Str(event.to_owned())),
            "github.run_attempt" => Ok(ExprValue::Str(attempt.to_owned())),
            "github.run_id" => Ok(ExprValue::Str(run_id.to_owned())),
            other => Err(format!("unexpected variable {other}")),
        })
    };
    assert_eq!(eval("push", "1", "100")?, ExprValue::Str("preview".to_owned()));
    assert_eq!(eval("push", "1", "101")?, ExprValue::Str("preview".to_owned()));
    assert_eq!(
        eval("push", "2", "100")?,
        ExprValue::Str("preview-run-100".to_owned())
    );
    assert_eq!(
        eval("workflow_dispatch", "1", "102")?,
        ExprValue::Str("preview-run-102".to_owned())
    );
    assert_eq!(
        eval("workflow_dispatch", "2", "103")?,
        ExprValue::Str("preview-run-103".to_owned())
    );
    Ok(())
}

#[test]
fn writer_jobs_queue_max() -> TestResult {
    let view = view_with(&[APP], BASE_TOML)?;
    let (_, json, _) = preview_files(&view)?;
    for id in ["publish-preview", "prune-previews"] {
        let concurrency = &json["jobs"][id]["concurrency"];
        assert_eq!(concurrency["group"], "preview-publish", "{id}");
        assert_eq!(concurrency["cancel-in-progress"], Value::Bool(false), "{id}");
        assert_eq!(concurrency["queue"], "max", "{id}");
    }
    Ok(())
}

fn shell_passes(script: &str, envs: &[(&str, &str)]) -> Result<bool, Box<dyn Error>> {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(script).env_clear();
    for (k, v) in envs {
        cmd.env(k, v);
    }
    Ok(cmd.status()?.success())
}

#[test]
fn branch_guard_precedes_checkout() -> TestResult {
    let view = view_with(&[APP], BASE_TOML)?;
    let (_, json, _) = preview_files(&view)?;
    let job = &json["jobs"]["preview-version"];
    let condition = job["if"].as_str().ok_or("missing preview-version if")?;
    assert_eq!(
        condition,
        "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}"
    );
    for git_ref in ["refs/heads/main", "refs/heads/MAIN"] {
        let evaluated = evaluate(condition, &|name| match name {
            "github.ref" => Ok(ExprValue::Str(git_ref.to_owned())),
            "github.event.repository.default_branch" => Ok(ExprValue::Str("main".to_owned())),
            other => Err(format!("unexpected variable {other}")),
        })?;
        assert_eq!(evaluated, ExprValue::Bool(true), "{git_ref}");
    }
    let steps = job["steps"].as_array().ok_or("missing steps")?;
    let guard = &steps[0];
    assert_eq!(guard["name"], "Check the branch");
    let script = guard["run"].as_str().ok_or("missing branch run")?;
    assert_eq!(script, "test \"$GITHUB_REF\" = \"$EXPECTED_REF\"");
    assert_eq!(
        guard["env"]["EXPECTED_REF"],
        "${{ format('refs/heads/{0}', github.event.repository.default_branch) }}"
    );
    assert!(shell_passes(
        script,
        &[("GITHUB_REF", "refs/heads/main"), ("EXPECTED_REF", "refs/heads/main")]
    )?);
    assert!(!shell_passes(
        script,
        &[("GITHUB_REF", "refs/heads/MAIN"), ("EXPECTED_REF", "refs/heads/main")]
    )?);
    let checkout_at = steps
        .iter()
        .position(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/checkout@"))
        })
        .ok_or("missing checkout")?;
    assert!(checkout_at > 0);
    for (index, step) in steps.iter().enumerate() {
        if index < checkout_at {
            assert!(step["if"].is_null(), "step {index} should run before checkout");
        } else {
            assert_eq!(
                step["if"], "${{ steps.status.outputs.state == 'open' }}",
                "step {index}"
            );
        }
    }
    Ok(())
}

#[test]
fn attempt_guard_is_first_step() -> TestResult {
    let view = view_with(&[APP], BASE_TOML)?;
    let (_, json, _) = preview_files(&view)?;
    let jobs = json["jobs"].as_object().ok_or("missing jobs")?;
    assert_eq!(
        jobs["preview-version"]["outputs"],
        serde_json::json!({
            "version": "${{ steps.version.outputs.version }}",
            "state": "${{ steps.status.outputs.state }}",
            "attempt": "${{ github.run_attempt }}",
        })
    );
    assert_eq!(
        jobs["publish-preview"]["outputs"],
        serde_json::json!({
            "release_state": "${{ steps.preview.outputs.state }}",
        })
    );
    let mut guarded = 0usize;
    for (id, job) in jobs {
        let steps = job["steps"].as_array().ok_or("missing steps")?;
        if id == "preview-version" || id == "prune-previews" {
            assert!(
                !steps.iter().any(|step| {
                    step["name"]
                        .as_str()
                        .is_some_and(|name| name.starts_with("Check the attempt"))
                }),
                "{id} must not carry an attempt guard"
            );
            continue;
        }
        guarded += 1;
        let first = &steps[0];
        assert_eq!(
            first["name"],
            "Check the attempt (rerun all jobs if this fails)",
            "{id}"
        );
        assert_eq!(
            first["env"]["EXPECTED_ATTEMPT"],
            "${{ needs.preview-version.outputs.attempt }}",
            "{id}"
        );
        assert_eq!(
            first["run"],
            "test \"$GITHUB_RUN_ATTEMPT\" = \"$EXPECTED_ATTEMPT\"",
            "{id}"
        );
        if id == "sums-preview" {
            let script = first["run"].as_str().ok_or("missing attempt run")?;
            assert!(shell_passes(
                script,
                &[("GITHUB_RUN_ATTEMPT", "1"), ("EXPECTED_ATTEMPT", "1")]
            )?);
            assert!(!shell_passes(
                script,
                &[("GITHUB_RUN_ATTEMPT", "2"), ("EXPECTED_ATTEMPT", "1")]
            )?);
            assert!(!shell_passes(
                script,
                &[("GITHUB_RUN_ATTEMPT", "1"), ("EXPECTED_ATTEMPT", "")]
            )?);
        }
        for protected in ["actions/checkout@", "actions/download-artifact@", "actions/attest-build-provenance@"] {
            if let Some(at) = steps.iter().position(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|uses| uses.starts_with(protected))
            }) {
                assert!(at > 0, "{id}: {protected} before attempt guard");
            }
        }
    }
    assert_ne!(guarded, 0);
    Ok(())
}

fn family_28_view(with_preview: bool) -> Result<(RepoView, Vec<String>), Box<dyn Error>> {
    let mut view = release_view(&[APP], None)?;
    let mut packages = Vec::new();
    let mut plz = "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npr_branch_prefix = \"release-plz-app-\"\ngit_only = true\n".to_owned();
    let mut release = "family_tag = \"tools-v{{ version }}\"\nattest = true\n".to_owned();
    let mut expected_archives = Vec::new();
    for index in 0..28 {
        let name = format!("pkg-{index:02}");
        let archive_prefix = format!("{PREFIX_48}{index:02}");
        let archive = format!("{archive_prefix}-linux-x64.tar.gz");
        assert_eq!(archive.len(), 67);
        packages.push(RustPackage {
            features: Vec::new(),
            name: PackageName::new(name.clone())?,
            version: Some("0.1.0".to_owned()),
            manifest: RepoPath::new("Cargo.toml")?,
            dependencies: Vec::new(),
            targets: vec![Target {
                name: TargetName::new(name.clone())?,
                kinds: vec![TargetKind::Bin],
                tests: false,
                doctest: false,
                source: None,
                requires_features: false,
                required_features: Vec::new(),
            }],
        });
        writeln!(plz, "\n[[package]]\nname = \"{name}\"\nrelease = false")?;
        writeln!(
            release,
            "\n[[binaries]]\npackage = \"{name}\"\nplatforms = [\"linux-x64\"]\nasset_name = \"{archive_prefix}-{{{{ platform }}}}\""
        )?;
        expected_archives.push(archive);
    }
    if with_preview {
        release.push_str("\n[preview]\n");
    }
    view.rust_metadata
        .get_mut(&RepoPath::new("Cargo.toml")?)
        .ok_or("missing root metadata")?
        .members = packages;
    view.files
        .insert(RepoPath::new("release-plz.toml")?, plz.into_bytes());
    view.files
        .insert(RELEASE_CONFIG_PATH, release.into_bytes());
    crate::pipeline::pin_for_keys(&mut view)?;
    crate::release_fixture::pin_at_least(
        &mut view,
        &format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch()),
    )?;
    Ok((view, expected_archives))
}

#[test]
fn many_archives_stay_under_the_run_limit() -> TestResult {
    let (with_preview, expected_archives) = family_28_view(true)?;
    let (without_preview, _) = family_28_view(false)?;
    let mut files_with = expected_files(&with_preview)?;
    let mut files_without = expected_files(&without_preview)?;
    assert_eq!(
        files_with.remove(&RELEASE_WORKFLOW_PATH),
        files_without.remove(&RELEASE_WORKFLOW_PATH),
        "release.yml must remain byte-identical with [preview]"
    );
    let preview_text = files_with
        .remove(&PREVIEW_WORKFLOW_PATH)
        .ok_or("missing preview.yml")?;
    let json = document(&preview_text)?;
    let jobs = json["jobs"].as_object().ok_or("missing jobs")?;
    let csv = expected_archives.join(",");
    let status = &jobs["preview-version"]["steps"]
        .as_array()
        .ok_or("missing version steps")?[4];
    assert_eq!(status["env"]["PREVIEW_ARCHIVES"], csv);
    let publish_steps = jobs["publish-preview"]["steps"]
        .as_array()
        .ok_or("missing publish steps")?;
    let tag_step = publish_steps
        .iter()
        .find(|step| step["id"] == "preview")
        .ok_or("missing preview step")?;
    assert_eq!(tag_step["env"]["PREVIEW_ARCHIVES"], csv);
    let pub_step = publish_steps
        .iter()
        .find(|step| step["name"] == "Publish the preview release")
        .ok_or("missing Publish step")?;
    assert_eq!(
        pub_step["env"]["PREVIEW_FILES"],
        format!("{csv},COMMIT,VERSION")
    );
    for (id, job) in jobs {
        for step in job["steps"].as_array().into_iter().flatten() {
            if let Some(run) = step["run"].as_str() {
                assert!(
                    run.chars().count() <= MAX_RUN_CHARACTERS,
                    "{id}: run exceeds {MAX_RUN_CHARACTERS}: {run}"
                );
            }
        }
    }
    let sums_step = jobs["sums-preview"]["steps"]
        .as_array()
        .ok_or("missing sums steps")?
        .iter()
        .find(|step| step["name"] == "Write SHA256SUMS")
        .ok_or("missing Write SHA256SUMS")?;
    assert_eq!(sums_step["working-directory"], "dist");
    assert_eq!(
        sums_step["run"],
        "sha256sum -- *.tar.gz COMMIT VERSION > SHA256SUMS"
    );
    Ok(())
}
