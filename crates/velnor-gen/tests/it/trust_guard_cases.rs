// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::io::Scratch;
use crate::trust_cargo_env::{config_files, files_setting_a_switch, names_a_switch};
use crate::trust_configs::{built, recorded, rendered_of};
use crate::trust_snapshot::{UPDATE_SWITCH, update_decision};
use crate::trust_window::{SNAPSHOT_DIR, holds_secret, refusals, registry, snapshot_of, verdict, verdict_in};

#[test]
fn the_update_switch_is_refused_whenever_ci_or_github_actions_is_set() {
    assert_eq!(update_decision(Some(OsStr::new("1")), None, None), Ok(true));
    assert_eq!(update_decision(None, None, None), Ok(false));
    assert_eq!(update_decision(Some(OsStr::new("0")), None, None), Ok(false));
    assert_eq!(update_decision(None, Some(OsStr::new("true")), Some(OsStr::new("true"))), Ok(false));
    for (ci, actions) in [(Some(OsStr::new("true")), None), (None, Some(OsStr::new("true"))), (Some(OsStr::new("1")), Some(OsStr::new("true")))] {
        let refused = update_decision(Some(OsStr::new("1")), ci, actions);
        assert!(refused.as_ref().is_err_and(|message| message.contains("CI or GITHUB_ACTIONS")), "{refused:?}");
    }
    assert_eq!(update_decision(Some(OsStr::new("1")), Some(OsStr::new("")), Some(OsStr::new(""))), Ok(true));
}

#[test]
fn a_config_text_that_names_an_update_switch_is_found_in_every_spelling() {
    for text in [
        "[env]\nUPDATE_TRUST_SNAPSHOTS = \"1\"\n",
        "[env]\nUPDATE_TRUST_SNAPSHOTS = { value = \"1\", force = true }\n",
        "[env.UPDATE_TRUST_SNAPSHOTS]\nvalue = \"1\"\nforce = true\n",
        "[env]\nupdate_trust_snapshots = \"1\"\n",
        "[env]\nUPDATE_GOLDENS = { value = \"1\", force = true }\n",
        "[env]\nCI = { value = \"\", force = true }\nUpdate_Goldens = \"1\"\n",
        "[profile.default]\nenv = { UPDATE_GOLDENS = \"1\" }\n",
    ] {
        assert!(names_a_switch(text), "{text}");
    }
    for text in ["[env]\nOTHER = \"1\"\n", "[build]\njobs = 1\n", ""] {
        assert!(!names_a_switch(text), "{text}");
    }
}

#[test]
fn every_environment_config_location_is_scanned_and_named() -> TestResult {
    let scratch = Scratch::new("trust-cargo-env")?;
    let root = scratch.repo();
    assert_eq!(files_setting_a_switch(&root)?, Vec::<String>::new());
    let setting = "[env]\nUPDATE_TRUST_SNAPSHOTS = { value = \"1\", force = true }\n";
    let files = [".cargo/config.toml", ".cargo/config", "crates/inner/.cargo/config.toml", ".config/nextest.toml"];
    for file in files {
        let path = root.join(file);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(&path, setting)?;
    }
    let ignored = root.join("target/.cargo/config.toml");
    fs::create_dir_all(ignored.parent().ok_or("no parent")?)?;
    fs::write(&ignored, setting)?;
    fs::write(root.join("other.toml"), setting)?;
    let found = files_setting_a_switch(&root)?;
    assert_eq!(found.len(), files.len(), "{found:?}");
    for file in files {
        assert!(found.iter().any(|path| path.ends_with(file)), "{file} missing from {found:?}");
    }
    Ok(())
}

#[test]
fn no_repository_config_sets_update_switches() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(!config_files(&root)?.is_empty(), "no environment config found under {}", root.display());
    assert_eq!(files_setting_a_switch(&root)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn every_built_and_recorded_tree_passes_the_structural_refusals() -> TestResult {
    let known = registry(Path::new(SNAPSHOT_DIR))?;
    let mut checked = 0;
    for (name, tree) in built()?.into_iter().chain(recorded()?) {
        assert_eq!(refusals(&tree, &known), Vec::<String>::new(), "{name}");
        checked += 1;
    }
    assert!(checked > 40, "{checked}");
    Ok(())
}

#[test]
fn the_registry_holds_every_mint_key_of_the_committed_snapshots() -> TestResult {
    let known = registry(Path::new(SNAPSHOT_DIR))?;
    for name in ["deps_app_private_key", "custom_app_key"] {
        assert!(known.contains(name), "{name} missing from {known:?}");
    }
    Ok(())
}

#[test]
fn an_update_refuses_a_recorded_tree_that_leaks_a_mint_key() -> TestResult {
    let built = built()?;
    let mut leaky = built[0].1.clone();
    leaky["jobs"]["consumer"] = json!({"runs-on": "ubuntu-26.04", "steps": [{"run": "make", "env": {"K": "${{ secrets.DEPS_APP_PRIVATE_KEY }}"}}]});
    let refused = rendered_of(&built, &[("sample--leaky--ci".to_owned(), leaky)]).err().ok_or("rendered")?;
    assert!(refused.to_string().contains("sample--leaky--ci: consumer: step 0 - reads the mint secret deps_app_private_key outside a mint"), "{refused}");
    Ok(())
}

#[test]
fn an_update_refuses_a_recorded_tree_that_inherits_every_secret_beside_a_mint_key() -> TestResult {
    let built = built()?;
    let tree = json!({"jobs": {"call": {"uses": "./.github/workflows/other.yml", "secrets": "inherit"}}});
    let refused = rendered_of(&built, &[("sample--inherit--ci".to_owned(), tree)]).err().ok_or("rendered")?;
    assert!(refused.to_string().contains("call: the job inherits every secret"), "{refused}");
    Ok(())
}

#[test]
fn an_update_refuses_a_minting_job_that_reads_the_whole_steps_context() -> TestResult {
    let mut built = built()?;
    let tree = &mut built[0].1;
    let id = tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .find(|(_, job)| job["steps"].as_array().is_some_and(|steps| steps.iter().any(crate::trust_window::mints)))
        .map(|(id, _)| id.clone())
        .ok_or("no minting job")?;
    tree["jobs"][&id]["steps"]
        .as_array_mut()
        .ok_or("no steps")?
        .push(json!({"name": "Dump", "run": "make", "env": {"ALL": "${{ toJSON(steps) }}"}}));
    let refused = rendered_of(&built, &[]).err().ok_or("rendered")?;
    assert!(refused.to_string().contains("reads the whole steps context"), "{refused}");
    Ok(())
}

#[test]
fn the_snapshot_test_fails_when_the_update_switch_meets_ci_or_github_actions() -> TestResult {
    let test = "trust_snapshot_cases::every_committed_trust_snapshot_equals_the_head_render";
    for variable in ["CI", "GITHUB_ACTIONS"] {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", test])
            .env_remove("CI")
            .env_remove("GITHUB_ACTIONS")
            .env(variable, "true")
            .env(UPDATE_SWITCH, "1")
            .output()?;
        let combined = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{variable}: {combined}");
        assert!(combined.contains("is refused while CI or GITHUB_ACTIONS is set"), "{variable}: {combined}");
    }
    Ok(())
}

#[test]
fn a_job_that_inherits_every_secret_is_snapshotted_in_any_spelling() {
    for inherit in ["inherit", "INHERIT", " inherit "] {
        let tree = json!({"jobs": {"call": {"uses": "./.github/workflows/other.yml", "secrets": inherit}}});
        assert!(snapshot_of(&tree)["jobs"]["call"].is_object(), "{inherit}");
    }
    let named = json!({"jobs": {"call": {"uses": "./.github/workflows/other.yml", "secrets": {"a": "b"}}}});
    assert!(snapshot_of(&named)["jobs"]["call"].is_null());
}

#[test]
fn a_job_that_mints_with_the_helper_is_snapshotted_without_any_secret_reference() {
    let tree = json!({"jobs": {"mint": {"runs-on": "ubuntu-26.04", "steps": [
        {"id": "t", "run": ". \"$VELNOR_EXEC\" app-token --owner=acme"},
        {"run": "make"}
    ]}, "plain": {"runs-on": "ubuntu-26.04", "steps": [{"run": "make"}]}}});
    let snapshot = snapshot_of(&tree);
    assert!(snapshot["jobs"]["mint"]["steps"].as_array().is_some_and(|steps| steps.len() == 2));
    assert!(snapshot["jobs"]["plain"].is_null());
}

#[test]
fn secrets_inherit_is_refused_only_where_a_mint_key_is_known() {
    let tree = json!({"jobs": {"call": {"uses": "./.github/workflows/other.yml", "secrets": "inherit"}}});
    assert_eq!(refusals(&tree, &BTreeSet::new()), Vec::<String>::new());
    let refused = refusals(&tree, &BTreeSet::from(["deps_app_private_key".to_owned()]));
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains("call: the job inherits every secret"), "{refused:?}");
}

#[test]
fn a_committed_secret_holding_job_that_no_longer_holds_a_secret_is_refused() -> TestResult {
    let (config, mut tree) = built()?.remove(0);
    verdict(&config, &tree)?;
    let id = tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .find(|(_, job)| holds_secret(job))
        .map(|(id, _)| id.clone())
        .ok_or("no secret-holding job")?;
    tree["jobs"][&id] = json!({"runs-on": "ubuntu-26.04", "steps": [{"run": "make"}]});
    let error = verdict(&config, &tree).err().ok_or("accepted")?;
    assert!(error.contains(&format!("job {id} has a committed snapshot and holds no secret")), "{error}");
    Ok(())
}

#[test]
fn a_committed_snapshot_with_an_edited_mint_secret_list_is_refused() -> TestResult {
    let (config, tree) = built()?.remove(0);
    let scratch = Scratch::new("trust-tamper")?;
    let dir = scratch.repo();
    let file = format!("{config}.json");
    let mut snapshot: Value = serde_json::from_str(&fs::read_to_string(Path::new(SNAPSHOT_DIR).join(&file))?)?;
    fs::write(dir.join(&file), serde_json::to_string(&snapshot)?)?;
    verdict_in(&dir, &config, &tree)?;
    snapshot["mint_secrets"] = json!(["a_key_nobody_mints_with"]);
    fs::write(dir.join(&file), serde_json::to_string(&snapshot)?)?;
    let error = verdict_in(&dir, &config, &tree).err().ok_or("accepted")?;
    assert!(error.contains("the mint secrets differ from the committed snapshot"), "{error}");
    Ok(())
}
