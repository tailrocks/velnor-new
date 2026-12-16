// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write as _;

use serde_json::{Value, json};
use velnor_gen::expected_files;
use velnor_model::{
    PackageName, PREVIEW_WORKFLOW_PATH, RELEASE_CONFIG_PATH, RELEASE_WORKFLOW_PATH, RepoPath,
    RepoView, RustPackage, Target, TargetKind, TargetName,
};
use velnor_rust::LOCK_PATH;

use crate::golden::{load, samples};
use crate::release_fixture::{APP, LOCK, Root, release_view};
use crate::yaml_tree::document;

mod cases;
mod limits;

pub(super) type TestResult = Result<(), Box<dyn Error>>;

pub(super) const FULL_CONDITION: &str = "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && !cancelled() && needs.preview-version.result == 'success' && (needs.preview-version.outputs.state == 'published' || (needs.publish-preview.result == 'success' && (needs.publish-preview.outputs.release_state == 'open' || needs.publish-preview.outputs.release_state == 'published'))) }}";

pub(super) fn attach_tools_mise(view: &mut RepoView) -> Result<(), Box<dyn Error>> {
    let mut tools_view = load(&samples().join("release-bin-family-tools"))?;
    for name in ["mise.toml", "mise.lock"] {
        let path = RepoPath::new(name)?;
        let bytes = tools_view
            .files
            .remove(&path)
            .ok_or_else(|| format!("{name} missing"))?;
        view.files.insert(path, bytes);
    }
    Ok(())
}

pub(crate) fn preview_tap_view(
    roots: &[Root],
    toml: &str,
    helper: &str,
) -> Result<RepoView, Box<dyn Error>> {
    let mut view = super::release_preview::view_with(roots, toml)?;
    attach_tools_mise(&mut view)?;
    crate::release_fixture::pin_at_least(&mut view, helper)?;
    Ok(view)
}

pub(crate) fn render_pair(
    view: &RepoView,
) -> Result<(String, Value, String, Value), Box<dyn Error>> {
    let mut files = expected_files(view)?;
    let preview_text = files
        .remove(&PREVIEW_WORKFLOW_PATH)
        .ok_or("preview.yml was not rendered")?;
    let release_text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    let preview_doc = document(&preview_text)?;
    let release_doc = document(&release_text)?;
    Ok((preview_text, preview_doc, release_text, release_doc))
}

fn binaries_view(
    bins: &[(&str, &str)],
    asset_prefix: Option<&str>,
    platforms: &[&str],
    extra_toml: &str,
    helper: &str,
) -> Result<RepoView, Box<dyn Error>> {
    let mut release_toml = String::from(
        "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n",
    );
    let mut release_plz = String::from(
        "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\ngit_only = true\n",
    );
    let plat_list = platforms
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut members = Vec::new();
    for (i, &(package, bin)) in bins.iter().enumerate() {
        let bin_line = if bin == package {
            String::new()
        } else {
            format!("bin = \"{bin}\"\n")
        };
        let asset_line = asset_prefix.map_or_default(|prefix| {
            format!("\nasset_name = \"{prefix}{i:02}-{{{{ platform }}}}\"")
        });
        writeln!(
            release_toml,
            "[[binaries]]\npackage = \"{package}\"\n{bin_line}platforms = [{plat_list}]{asset_line}"
        )?;
        writeln!(
            release_plz,
            "\n[[package]]\nname = \"{package}\"\nrelease = false"
        )?;
        members.push(RustPackage {
            name: PackageName::new(package)?,
            version: Some("0.1.0".to_owned()),
            manifest: RepoPath::new("Cargo.toml")?,
            features: Vec::new(),
            dependencies: Vec::new(),
            targets: vec![Target {
                name: TargetName::new(bin)?,
                kinds: vec![TargetKind::Bin],
                tests: false,
                doctest: false,
                source: None,
                requires_features: false,
                required_features: Vec::new(),
            }],
        });
    }
    release_toml.push_str(extra_toml);
    let mut view = release_view(&[APP], Some(&release_toml))?;
    attach_tools_mise(&mut view)?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
    view.files
        .insert(RELEASE_CONFIG_PATH, release_toml.into_bytes());
    view.files
        .insert(RepoPath::new("release-plz.toml")?, release_plz.into_bytes());
    if let Some(meta) = view.rust_metadata.get_mut(&RepoPath::new("Cargo.toml")?) {
        meta.members = members;
    }
    Ok(view)
}

pub(super) fn many_formula_view(
    count: usize,
    bin_prefix: &str,
    asset_prefix: &str,
    with_preview: bool,
    helper: &str,
) -> Result<RepoView, Box<dyn Error>> {
    let pairs: Vec<(String, String)> = (0..count)
        .map(|i| (format!("app{i:02}"), format!("{bin_prefix}{i:02}")))
        .collect();
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_str()))
        .collect();
    let extra = if with_preview {
        "[preview]\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
    } else {
        "[tap]\nrepo = \"acme/homebrew-tools\"\n"
    };
    binaries_view(&refs, Some(asset_prefix), &["linux-x64"], extra, helper)
}

#[test]
fn preview_tap_permissions_preflight_confinement_and_revoke() -> TestResult {
    cases::permissions_preflight_confinement_and_revoke()
}

#[test]
fn two_binary_preview_tap_custom_secrets_order_and_release_byte_identity() -> TestResult {
    let floor = format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch());
    let tap = "[tap]\nrepo = \"acme/homebrew-tools\"\napp_id_secret = \"CUSTOM_TAP_ID\"\napp_key_secret = \"CUSTOM_TAP_KEY\"\n";
    let extra_with = format!("[preview]\nkeep = 7\n{tap}");
    let bins = [("app", "app"), ("tools", "tools")];
    let plats = ["linux-x64", "linux-arm64"];
    let view_with = binaries_view(&bins, None, &plats, &extra_with, &floor)?;
    let view_without = binaries_view(&bins, None, &plats, tap, &floor)?;
    let (preview_text, preview_doc, release_text, release_doc) = render_pair(&view_with)?;
    let without_files = expected_files(&view_without)?;
    assert_eq!(
        release_text,
        without_files
            .get(&RELEASE_WORKFLOW_PATH)
            .cloned()
            .unwrap_or_default()
    );
    cases::assert_two_binary_and_custom_secrets(&preview_text, &preview_doc, &release_doc)
}

#[test]
fn tap_without_preview_and_preview_without_tap_emit_only_configured_jobs() -> TestResult {
    let floor = format!("0.1.{}", velnor_model::helper_gates::PREVIEW_HELPER.patch());
    let tap_only = preview_tap_view(
        &[APP],
        "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n",
        &floor,
    )?;
    assert!(!expected_files(&tap_only)?.contains_key(&PREVIEW_WORKFLOW_PATH));

    let preview_only = preview_tap_view(
        &[APP],
        "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\n[preview]\nkeep = 5\n",
        &floor,
    )?;
    let preview_only_text = expected_files(&preview_only)?
        .remove(&PREVIEW_WORKFLOW_PATH)
        .ok_or("missing preview.yml")?;
    let doc = document(&preview_only_text)?;
    assert!(doc["jobs"]["notify-tap"].is_null());
    assert!(!preview_only_text.contains("concurrency-cancels-release"));
    assert_eq!(preview_only_text.matches("velnor-ci revoke-token").count(), 0);
    assert_eq!(
        doc["jobs"]["publish-preview"]["outputs"],
        json!({ "release_state": "${{ steps.preview.outputs.state }}" })
    );
    let prune_steps = doc["jobs"]["prune-previews"]["steps"]
        .as_array()
        .ok_or("missing prune steps")?;
    let prune_run = prune_steps
        .last()
        .and_then(|s| s["run"].as_str())
        .ok_or("missing prune run")?;
    assert!(prune_run.contains("--keep-tag=\"preview-$COMMIT\""), "{prune_run}");
    assert!(!prune_run.contains("--tap"), "{prune_run}");
    Ok(())
}

#[test]
fn preview_published_condition_and_failed_job_replay() -> TestResult {
    limits::preview_published_condition_and_failed_job_replay()
}

#[test]
fn self_hosted_pools_route_preview_post_publish_jobs_to_credentials() -> TestResult {
    limits::self_hosted_pools_route_preview_post_publish_jobs_to_credentials()
}

#[test]
fn notify_tap_timeouts_and_28_name_64_char_boundary() -> TestResult {
    limits::timeouts_and_28_name_64_char_boundary()
}
