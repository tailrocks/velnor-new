// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write as _;

use serde_json::{Value, json};
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{
    PackageName, RELEASE_CONFIG_PATH, RELEASE_WORKFLOW_PATH, RepoPath, RepoView, RustPackage,
    Target, TargetKind, TargetName,
};
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::release_family_fixture::{TOOLS_LIKE, family_view, generate};
use crate::release_fixture::{APP, LOCK, RELEASE_HELPER_FLOOR, release_view};
use crate::yaml_tree::document;

fn sample_release(name: &str) -> Result<(String, Value), Box<dyn Error>> {
    let view = load(&samples().join(name))?;
    let text = expected_files(&view)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml missing")?;
    let doc = document(&text)?;
    Ok((text, doc))
}

fn assert_tap_job(
    doc: &Value,
    expected_id_secret: &str,
    expected_key_secret: &str,
    expected_repo: &str,
    expected_formulas: &[&str],
) -> Result<(), Box<dyn Error>> {
    let job = &doc["jobs"]["notify-tap"];
    assert!(job.is_object(), "missing notify-tap job");
    assert_eq!(job["needs"], json!(["gate", "family", "publish-family"]));
    assert_eq!(job["environment"], json!("release"));
    assert_eq!(job["permissions"], json!({}));
    assert_eq!(job["runs-on"], json!("ubuntu-26.04"));
    let job_if = job["if"].as_str().ok_or("missing notify-tap if")?;
    assert!(job_if.contains("needs.gate.outputs.ready == 'true'"), "{job_if}");
    assert!(job_if.contains("github.ref_type == 'tag'"), "{job_if}");
    assert!(job_if.contains("needs.family.outputs.build == 'true'"), "{job_if}");
    assert!(!job.to_string().contains("github.token"));

    let steps = job["steps"].as_array().ok_or("notify-tap missing steps")?;
    assert!(!steps.iter().any(|step| {
        step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("actions/checkout"))
    }));

    let (owner, name) = expected_repo.split_once('/').ok_or("bad repo")?;
    let app_step = steps
        .iter()
        .find(|step| step["id"] == "app")
        .ok_or("missing app step")?;
    assert_eq!(
        app_step["env"]["VELNOR_APP_CLIENT_ID"],
        json!(format!("${{{{ secrets.{expected_id_secret} }}}}"))
    );
    assert_eq!(
        app_step["env"]["VELNOR_APP_PRIVATE_KEY"],
        json!(format!("${{{{ secrets.{expected_key_secret} }}}}"))
    );
    assert_eq!(
        app_step["run"],
        json!(format!(
            "velnor-ci app-token --owner={owner} --repository={name} --permission=actions:write"
        ))
    );

    assert_tap_token_scope(steps, expected_repo, expected_formulas)?;
    Ok(())
}

fn assert_tap_token_scope(
    steps: &[Value],
    expected_repo: &str,
    expected_formulas: &[&str],
) -> Result<(), Box<dyn Error>> {
    let dispatch_steps: Vec<&Value> = steps
        .iter()
        .filter(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains("homebrew dispatch"))
        })
        .collect();
    assert_eq!(dispatch_steps.len(), expected_formulas.len());
    for (step, formula) in dispatch_steps.iter().zip(expected_formulas) {
        assert_eq!(
            step["if"],
            json!("${{ !cancelled() && steps.app.outcome == 'success' && steps.app.outputs.token != '' }}")
        );
        assert_eq!(step["env"]["GITHUB_TOKEN"], json!("${{ steps.app.outputs.token }}"));
        assert_eq!(
            step["run"],
            json!(format!(
                "velnor-ci homebrew dispatch --tap={expected_repo} --formula={formula} --tag=\"$TAG\""
            ))
        );
    }

    let revoke = steps.last().ok_or("missing last step")?;
    assert_eq!(revoke["if"], json!("${{ always() && steps.app.outputs.token != '' }}"));
    assert_eq!(revoke["run"], json!("velnor-ci revoke-token"));
    assert_eq!(revoke["env"]["VELNOR_APP_TOKEN"], json!("${{ steps.app.outputs.token }}"));

    let token_expr = "${{ steps.app.outputs.token }}";
    for step in steps {
        let serialized = step.to_string();
        if serialized.contains(token_expr) {
            let is_dispatch = step["run"]
                .as_str()
                .is_some_and(|run| run.contains("homebrew dispatch"));
            let is_revoke = step["run"].as_str() == Some("velnor-ci revoke-token");
            assert!(is_dispatch || is_revoke, "unexpected token use in {step}");
            if is_dispatch {
                let mut rest = step.clone();
                rest["env"]["GITHUB_TOKEN"] = Value::Null;
                assert!(!rest.to_string().contains(token_expr));
            } else {
                let mut rest = step.clone();
                rest["env"]["VELNOR_APP_TOKEN"] = Value::Null;
                assert!(!rest.to_string().contains(token_expr));
            }
        }
    }
    Ok(())
}

fn assert_family_tap_step(doc: &Value, expected_pairs: &[(&str, &str)]) -> Result<(), Box<dyn Error>> {
    let steps = doc["jobs"]["family"]["steps"]
        .as_array()
        .ok_or("missing family steps")?;
    let step = steps
        .iter()
        .find(|s| s["id"] == "family")
        .ok_or("missing family tag step")?;
    let run = step["run"].as_str().ok_or("missing run")?;
    assert!(run.contains("--require-stable-version"), "{run}");
    let raw_assets = step["env"]["VELNOR_TAP_LINUX_X64_ASSETS"]
        .as_str()
        .ok_or("missing VELNOR_TAP_LINUX_X64_ASSETS")?;
    assert!(!raw_assets.contains("${{"), "{raw_assets}");
    let parsed: Vec<(String, String)> = serde_json::from_str(raw_assets)?;
    let expected: Vec<(String, String)> = expected_pairs
        .iter()
        .map(|(f, a)| ((*f).to_owned(), (*a).to_owned()))
        .collect();
    assert_eq!(parsed, expected);
    Ok(())
}

#[test]
fn recorded_tap_samples_enforce_security_and_family_tag_contract() -> TestResult {
    let (_, default_doc) = sample_release("release-bin-family-tap")?;
    assert_tap_job(
        &default_doc,
        "TAP_DISPATCH_APP_ID",
        "TAP_DISPATCH_APP_PRIVATE_KEY",
        "tailrocks/homebrew-tap",
        &["app"],
    )?;
    assert_family_tap_step(&default_doc, &[("app", "app-x86_64-unknown-linux-musl.tar.gz")])?;

    let (_, custom_doc) = sample_release("release-bin-family-tap-custom")?;
    assert_tap_job(
        &custom_doc,
        "TABLEROCK_TAP_APP_ID",
        "TABLEROCK_TAP_APP_KEY",
        "tailrocks/homebrew-tablerock",
        &["tablerock"],
    )?;
    assert_family_tap_step(
        &custom_doc,
        &[("tablerock", "tablerock-x86_64-unknown-linux-musl.tar.gz")],
    )?;
    Ok(())
}

#[test]
fn two_binary_view_renders_ordered_dispatches_and_timeout_12() -> TestResult {
    let config = format!(
        "family_trigger = \"tag_push\"\nattest = true\n{TOOLS_LIKE}[tap]\nrepo = \"acme/homebrew-tools\"\n"
    );
    let view = family_view(RELEASE_HELPER_FLOOR, &config, false)?;
    assert!(view.files.contains_key(&LOCK_PATH));
    let (text, _) = generate(RELEASE_HELPER_FLOOR, &config)?;
    let doc = document(&text)?;
    assert_eq!(doc["jobs"]["notify-tap"]["timeout-minutes"], json!(12));
    assert_tap_job(
        &doc,
        "TAP_DISPATCH_APP_ID",
        "TAP_DISPATCH_APP_PRIVATE_KEY",
        "acme/homebrew-tools",
        &["app", "tools"],
    )?;
    assert_family_tap_step(
        &doc,
        &[
            ("app", "app-x86_64-unknown-linux-musl.tar.gz"),
            ("tools", "tools-x86_64-unknown-linux-musl.tar.gz"),
        ],
    )?;
    Ok(())
}

fn fifty_formula_view(helper_version: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut release_toml =
        String::from("family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n");
    let mut release_plz = String::from(
        "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\ngit_only = true\n",
    );
    let mut members = Vec::new();
    for i in 0..50 {
        let name = format!("app{i:02}");
        let _ = writeln!(
            release_toml,
            "[[binaries]]\npackage = \"{name}\"\nplatforms = [\"linux-x64\"]\nasset_name = \"a{i:02}-{{{{ platform }}}}\""
        );
        let _ = writeln!(release_plz, "\n[[package]]\nname = \"{name}\"\nrelease = false");
        members.push(RustPackage {
            name: PackageName::new(&name)?,
            version: Some("0.1.0".to_owned()),
            manifest: RepoPath::new("Cargo.toml")?,
            features: Vec::new(),
            dependencies: Vec::new(),
            targets: vec![Target {
                name: TargetName::new(&name)?,
                kinds: vec![TargetKind::Bin],
                tests: false,
                doctest: false,
                source: None,
                requires_features: false,
                required_features: Vec::new(),
            }],
        });
    }
    release_toml.push_str("[tap]\nrepo = \"acme/homebrew-tools\"\n");
    let mut view = release_view(&[APP], Some(&release_toml))?;
    let mut tools_view = load(&samples().join("release-bin-family-tools"))?;
    let mise_toml = RepoPath::new("mise.toml")?;
    let mise_lock = RepoPath::new("mise.lock")?;
    view.files.insert(
        mise_toml.clone(),
        tools_view
            .files
            .remove(&mise_toml)
            .ok_or("mise.toml missing")?,
    );
    view.files.insert(
        mise_lock.clone(),
        tools_view
            .files
            .remove(&mise_lock)
            .ok_or("mise.lock missing")?,
    );
    view.files.insert(
        LOCK_PATH,
        LOCK.replace("0.1.81", helper_version).into_bytes(),
    );
    view.files
        .insert(RELEASE_CONFIG_PATH, release_toml.into_bytes());
    view.files
        .insert(RepoPath::new("release-plz.toml")?, release_plz.into_bytes());
    if let Some(meta) = view.rust_metadata.get_mut(&RepoPath::new("Cargo.toml")?) {
        meta.members = members;
    }
    Ok(view)
}

#[test]
fn fifty_formula_boundary_renders_timeout_60_and_enforces_helper_gate() -> TestResult {
    let below = fifty_formula_view("0.1.131")?;
    assert!(matches!(
        expected_files(&below),
        Err(GenerateError::ConfigKeyHelperTooOld { file, key, .. })
            if file == ".velnor/release.toml" && key == "tap"
    ));

    let at_floor = fifty_formula_view(RELEASE_HELPER_FLOOR)?;
    let files = expected_files(&at_floor)?;
    let text = files
        .get(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml missing")?;
    let doc = document(text)?;
    assert_eq!(doc["jobs"]["notify-tap"]["timeout-minutes"], json!(60));
    let expected_names: Vec<String> = (0..50).map(|i| format!("app{i:02}")).collect();
    let expected_refs: Vec<&str> = expected_names.iter().map(String::as_str).collect();
    assert_tap_job(
        &doc,
        "TAP_DISPATCH_APP_ID",
        "TAP_DISPATCH_APP_PRIVATE_KEY",
        "acme/homebrew-tools",
        &expected_refs,
    )?;
    let expected_pairs: Vec<(&str, String)> = (0..50)
        .map(|i| (expected_refs[i], format!("a{i:02}-linux-x64.tar.gz")))
        .collect();
    let pair_refs: Vec<(&str, &str)> = expected_pairs
        .iter()
        .map(|(f, a)| (*f, a.as_str()))
        .collect();
    assert_family_tap_step(&doc, &pair_refs)?;
    Ok(())
}
