// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{PREVIEW_WORKFLOW_PATH, RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::release_fixture::{APP, LOCK, release_view};
use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

const MACOS_ARM64_DIGEST: &str =
    "macos-arm64 = \"39431db3aeccf193088fa8845896c627e3da004f683d4d4699d3d697c808c607\"\n";
const BUN_MAC_SHA: &str = "c240d7f0ccb90c263a849fcdb09b7ee62630d921348ed6aafda86b9d577bc510";
const BUN_MAC_URL: &str =
    "https://github.com/oven-sh/bun/releases/download/bun-v1.4.4/bun-darwin-aarch64.zip";

fn assets_view(release_toml: &str, with_bun: bool) -> Result<RepoView, Box<dyn Error>> {
    let mut view = release_view(&[APP], Some(release_toml))?;
    if with_bun {
        let mise_path = RepoPath::new("mise.toml")?;
        let mise = String::from_utf8(view.files.get(&mise_path).cloned().unwrap_or_default())?;
        view.files
            .insert(mise_path, format!("{mise}bun = \"1.4.4\"\n").into_bytes());
        let mise_lock_path = RepoPath::new("mise.lock")?;
        let mise_lock =
            String::from_utf8(view.files.get(&mise_lock_path).cloned().unwrap_or_default())?;
        view.files.insert(
            mise_lock_path,
            format!("{mise_lock}\n[[tools.bun]]\nversion = \"1.4.4\"\nbackend = \"core:bun\"\nspecifiers = [\"1.4.4\"]\n\n[tools.bun.\"platforms.linux-arm64\"]\nchecksum = \"sha256:baa6bb36f51d6e58561e02bbea825038a9df454f673d6d776e8bbf86f8c7850e\"\nurl = \"https://github.com/oven-sh/bun/releases/download/bun-v1.4.4/bun-linux-aarch64.zip\"\n\n[tools.bun.\"platforms.linux-x64\"]\nchecksum = \"sha256:bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c\"\nurl = \"https://github.com/oven-sh/bun/releases/download/bun-v1.4.4/bun-linux-x64.zip\"\n\n[tools.bun.\"platforms.macos-arm64\"]\nchecksum = \"sha256:{BUN_MAC_SHA}\"\nurl = \"{BUN_MAC_URL}\"\n")
                .into_bytes(),
        );
    }
    let plz_path = RepoPath::new("release-plz.toml")?;
    let plz = String::from_utf8(view.files.get(&plz_path).cloned().unwrap_or_default())?;
    view.files.insert(
        plz_path,
        plz.replacen("name = \"app\"\n", "name = \"app\"\nrelease = false\n", 1)
            .into_bytes(),
    );
    let lock = String::from_utf8(view.files.get(&LOCK_PATH).cloned().unwrap_or_default())?;
    if !lock.contains("macos-arm64 = ") {
        view.files
            .insert(LOCK_PATH, format!("{lock}{MACOS_ARM64_DIGEST}").into_bytes());
    }
    Ok(view)
}

fn assert_step_scoped_env(steps: &[Value], build_indices: &[usize], dev_dir: &str) {
    for (idx, step) in steps.iter().enumerate() {
        let found = step["env"]["DEVELOPER_DIR"].as_str();
        if build_indices.contains(&idx) {
            assert_eq!(found, Some(dev_dir), "step {idx} missing DEVELOPER_DIR");
        } else {
            assert_eq!(found, None, "step {idx} leaked DEVELOPER_DIR");
        }
    }
}

#[test]
fn renders_locked_asset_tools_and_step_scoped_env_in_release_and_preview() -> TestResult {
    let dev_dir = "/Applications/Xcode_26.1.app/Contents/Developer";
    let toml = format!(
        "family_tag = \"tools-v{{{{ version }}}}\"\nfamily_trigger = \"tag_push\"\nattest = true\ncommit_file = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun --no-env-file --config=/dev/null package.ts\", \"bun --no-env-file --config=/dev/null verify.ts\"]\ntimeout_minutes = 75\n[assets.env]\nDEVELOPER_DIR = \"{dev_dir}\"\n[preview]\nkeep = 5\n"
    );
    let view = assets_view(&toml, true)?;
    let files = expected_files(&view)?;
    let release = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    let preview = files.get(&PREVIEW_WORKFLOW_PATH).ok_or("no preview.yml")?;

    let rel_doc: Value = document(release)?;
    let rel_job = &rel_doc["jobs"]["build-asset-macos-app"];
    assert_eq!(rel_job["runs-on"], "macos-26");
    assert_eq!(rel_job["timeout-minutes"], 75);
    assert_eq!(rel_job["permissions"]["contents"], "read");
    assert!(rel_job["environment"].is_null());
    assert!(rel_job["env"]["DEVELOPER_DIR"].is_null());
    let rel_steps = rel_job["steps"].as_array().ok_or("no steps")?;
    assert_eq!(rel_steps[0]["with"]["fetch-depth"], 0);
    assert_eq!(
        rel_steps[5]["env"]["VELNOR_MISE_CONFIG"],
        "tools = { \"bun\" = \"1.4.4\" }"
    );
    let lock_val = rel_steps[6]["env"]["VELNOR_MISE_LOCK"]
        .as_str()
        .ok_or("missing VELNOR_MISE_LOCK")?;
    assert!(lock_val.contains(BUN_MAC_SHA) && lock_val.contains(BUN_MAC_URL));
    assert!(!lock_val.contains("rust") && !lock_val.contains("mr-boxington"));
    assert_eq!(
        rel_steps[7]["run"],
        "mise -C \"$RUNNER_TEMP/mise-release\" --no-env --no-hooks install --locked"
    );
    assert_eq!(rel_steps[8]["env"]["VELNOR_COMMIT"], "${{ github.sha }}");
    assert_eq!(
        rel_steps[8]["env"]["VELNOR_TAG"],
        "${{ needs.family.outputs.tag }}"
    );
    assert_step_scoped_env(rel_steps, &[8, 9], dev_dir);
    assert_eq!(rel_steps[10]["with"]["name"], "asset-macos-app");
    assert_eq!(rel_steps[10]["with"]["path"], "dist/app-macos.zip");

    let prev_doc: Value = document(preview)?;
    let prev_job = &prev_doc["jobs"]["build-asset-macos-app"];
    assert!(prev_job["env"]["DEVELOPER_DIR"].is_null());
    let prev_steps = prev_job["steps"].as_array().ok_or("no steps")?;
    assert_eq!(
        prev_steps[0]["name"],
        "Check the attempt (rerun all jobs if this fails)"
    );
    assert_eq!(prev_steps[1]["id"], "source");
    assert_eq!(prev_steps[9]["env"]["VELNOR_COMMIT"], "${{ github.sha }}");
    assert!(prev_steps[9]["env"]["VELNOR_TAG"].is_null());
    assert_step_scoped_env(prev_steps, &[9, 10], dev_dir);
    assert!(preview.contains("sha256sum -- *.tar.gz app-macos.zip COMMIT VERSION > SHA256SUMS"));
    assert!(preview.contains("app-x86_64-unknown-linux-musl.tar.gz,app-macos.zip"));
    assert!(release.contains("Verify the build provenance of app-macos.zip"));
    Ok(())
}

#[test]
fn requires_asset_builds_alongside_optional_platforms_and_refuses_unlocked_mise() -> TestResult {
    let opt_toml = "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\noptional_platforms = [\"macos-arm64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n";
    let opt_files = expected_files(&assets_view(opt_toml, false)?)?;
    let opt_rel = opt_files
        .get(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    let opt_doc: Value = document(opt_rel)?;
    let sums_if = opt_doc["jobs"]["sums-family"]["if"]
        .as_str()
        .ok_or("missing sums-family.if")?;
    assert!(sums_if.contains("needs.build-asset-macos-app.result == 'success'"));
    for job_name in ["sums-family", "verify-family", "publish-family"] {
        let steps = opt_doc["jobs"][job_name]["steps"]
            .as_array()
            .ok_or("no steps")?;
        let dl = steps
            .iter()
            .find(|s| s["with"]["name"] == "asset-macos-app")
            .ok_or("missing asset download")?;
        assert!(dl["continue-on-error"].is_null(), "{job_name}");
    }

    let mut no_lock = assets_view(
        "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\n[[binaries]]\npackage = \"app\"\ntarget = \"gnu\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\ntools = [\"bun\"]\nrun = [\"bun x.ts\"]\n",
        true,
    )?;
    let mise_path = RepoPath::new("mise.toml")?;
    let mise = String::from_utf8(no_lock.files.get(&mise_path).cloned().unwrap_or_default())?;
    no_lock.files.insert(
        mise_path,
        format!("{mise}\n[settings]\nlockfile = false\n").into_bytes(),
    );
    assert!(matches!(
        expected_files(&no_lock),
        Err(GenerateError::ReleaseLockfileDisabled { .. })
    ));
    Ok(())
}

#[test]
fn renders_without_mise_when_tools_empty_and_deduplicates_tar_gz_in_preview_sums() -> TestResult {
    let toml = "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"docs\"\nfile = \"dist/docs.tar.gz\"\nruns_on = \"ubuntu-26.04\"\nrun = [\"echo build\"]\n[preview]\n";
    let view = assets_view(toml, false)?;
    let files = expected_files(&view)?;
    let preview = files.get(&PREVIEW_WORKFLOW_PATH).ok_or("no preview.yml")?;
    let prev_doc: Value = document(preview)?;
    let steps = prev_doc["jobs"]["build-asset-docs"]["steps"]
        .as_array()
        .ok_or("no steps")?;
    assert!(
        !steps
            .iter()
            .any(|s| s["uses"].as_str().is_some_and(|u| u.contains("mise-action")))
    );
    assert_eq!(steps[3]["name"], "Build docs");
    assert_eq!(steps[3]["run"], "echo build");
    assert!(preview.contains("sha256sum -- *.tar.gz COMMIT VERSION > SHA256SUMS"));
    assert!(preview.contains("app-x86_64-unknown-linux-musl.tar.gz,docs.tar.gz"));
    Ok(())
}

#[test]
fn enforces_helper_pin_self_hosted_and_gate_runner_rules_for_assets() -> TestResult {
    let toml = "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n";
    let mut old = assets_view(toml, false)?;
    old.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", "0.1.131").into_bytes());
    assert!(matches!(
        expected_files(&old),
        Err(GenerateError::ConfigKeyHelperTooOld { key: "assets", .. })
    ));

    let mut self_hosted = assets_view(toml, false)?;
    self_hosted.files.insert(
        CONFIG_PATH,
        b"runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\nself_hosted_only = true\n".to_vec(),
    );
    assert!(matches!(
        expected_files(&self_hosted),
        Err(GenerateError::HostedLabelWritten {
            key: "assets.runs_on",
            ref label,
        }) if label == "macos-26"
    ));

    let gate_toml = format!(
        "family_tag = \"tools-v{{{{ version }}}}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"gate-asset\"\nfile = \"dist/gate.zip\"\nruns_on = \"{}\"\nrun = [\"echo ok\"]\n",
        crate::gate_runner::GATE_SET
    );
    let mut gated = assets_view(&gate_toml, false)?;
    gated.files.insert(
        CONFIG_PATH,
        format!(
            "full_run = \"off\"\nrunner = '{}'\n{}",
            crate::gate_runner::SCALE_SET,
            crate::gate_runner::declared(crate::gate_runner::GATE_SET)
        )
        .into_bytes(),
    );
    assert!(matches!(
        expected_files(&gated),
        Err(GenerateError::GateRunnerRunsReleaseCheck(ref label)) if label == crate::gate_runner::GATE_SET
    ));
    Ok(())
}

#[test]
fn renders_workflow_run_family_asset_build_against_verified_commit() -> TestResult {
    let toml = "family_tag = \"tools-v{{ version }}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-macos.zip\"\nruns_on = \"macos-26\"\nrun = [\"echo build\"]\n";
    let view = assets_view(toml, false)?;
    let files = expected_files(&view)?;
    let release = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    let doc: Value = document(release)?;
    let steps = doc["jobs"]["build-asset-macos-app"]["steps"]
        .as_array()
        .ok_or("no steps")?;
    assert_eq!(
        steps[1]["env"]["VERIFIED"],
        "${{ github.event.workflow_run.head_sha }}"
    );
    assert_eq!(
        steps[2]["env"]["VELNOR_COMMIT"],
        "${{ github.event.workflow_run.head_sha }}"
    );
    Ok(())
}
