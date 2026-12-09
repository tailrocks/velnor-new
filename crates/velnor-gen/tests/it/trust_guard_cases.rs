// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use serde_json::json;

use crate::facts::TestResult;
use crate::io::Scratch;
use crate::trust_cargo_env::{forbidden_cargo_env, sets_update_switch};
use crate::trust_configs::{built, recorded, rendered_of};
use crate::trust_snapshot::{UPDATE_SWITCH, update_decision};
use crate::trust_window::{SNAPSHOT_DIR, refusals, registry};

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
fn a_cargo_env_table_that_names_the_update_switch_is_found_in_every_spelling() -> TestResult {
    for text in [
        "[env]\nUPDATE_TRUST_SNAPSHOTS = \"1\"\n",
        "[env]\nUPDATE_TRUST_SNAPSHOTS = { value = \"1\", force = true }\n",
        "[env]\nUPDATE_TRUST_SNAPSHOTS = { value = \"1\" }\n",
        "[env.UPDATE_TRUST_SNAPSHOTS]\nvalue = \"1\"\nforce = true\n",
        "[env]\nupdate_trust_snapshots = \"1\"\n",
        "[build]\njobs = 1\n\n[env]\nOTHER = \"x\"\nUPDATE_TRUST_SNAPSHOTS = \"1\"\n",
    ] {
        assert!(sets_update_switch(text)?, "{text}");
    }
    for text in ["[env]\nOTHER = \"1\"\n", "[build]\njobs = 1\n", "[alias]\nUPDATE_TRUST_SNAPSHOTS = \"x\"\n", ""] {
        assert!(!sets_update_switch(text)?, "{text}");
    }
    Ok(())
}

#[test]
fn a_cargo_config_file_that_sets_the_update_switch_is_named() -> TestResult {
    let scratch = Scratch::new("trust-cargo-env")?;
    let root = scratch.repo();
    assert_eq!(forbidden_cargo_env(&root)?, Vec::<String>::new());
    fs::create_dir_all(root.join(".cargo"))?;
    fs::write(root.join(".cargo/config.toml"), "[env]\nUPDATE_TRUST_SNAPSHOTS = { value = \"1\", force = true }\n")?;
    fs::write(root.join(".cargo/config"), "[env]\nUPDATE_TRUST_SNAPSHOTS = \"1\"\n")?;
    let found = forbidden_cargo_env(&root)?;
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found.iter().any(|path| path.ends_with(".cargo/config.toml")) && found.iter().any(|path| path.ends_with(".cargo/config")), "{found:?}");
    Ok(())
}

#[test]
fn no_cargo_config_of_the_crate_or_the_workspace_sets_the_update_switch() -> TestResult {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    for root in [crate_dir.to_path_buf(), crate_dir.join("../..")] {
        assert_eq!(forbidden_cargo_env(&root)?, Vec::<String>::new());
    }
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
