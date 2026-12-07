// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::base_save::{jobs, names, step};
use crate::facts::TestResult;

const SAVES: &[&str] = &[
    "velnor-ci inputs save",
    "Decide whether to save the build directory",
    "Save the target cache",
    "Record the target cache key",
];

const AUDIT: &str = "velnor-ci inputs audit --root .";

fn test_lane(helper: &str) -> Result<String, Box<dyn std::error::Error>> {
    jobs(helper, "shape = \"lint-test\"\n")?
        .into_iter()
        .find(|(id, _)| id == "rust-test")
        .map(|(_, lane)| lane)
        .ok_or_else(|| "no rust-test job".into())
}

fn position(order: &[String], name: &str) -> Result<usize, Box<dyn std::error::Error>> {
    order
        .iter()
        .position(|candidate| candidate == name)
        .ok_or_else(|| format!("no step {name}").into())
}

#[test]
fn the_split_test_lane_audits_the_build_before_it_prunes_and_saves() -> TestResult {
    let lane = test_lane("0.1.116")?;
    let order = names(&lane);
    let audit = position(&order, AUDIT)?;
    for save in SAVES {
        assert!(audit < position(&order, save)?, "{save}: {order:?}");
    }
    Ok(())
}

#[test]
fn the_split_test_lane_saves_only_after_the_audit_passed() -> TestResult {
    let lane = test_lane("0.1.116")?;
    let saved = step(&lane, "velnor-ci inputs save").ok_or("missing save")?;
    let record = step(&lane, "Record that the build can be saved").ok_or("missing save gate")?;
    assert!(
        record.contains("steps.audit_1.outcome == ''success''"),
        "{record}"
    );
    assert!(
        saved.contains("steps.saveable.outcome == ''success''"),
        "{saved}"
    );
    Ok(())
}

#[test]
fn a_helper_below_0_1_116_keeps_the_audit_after_the_saves_in_the_split_test_lane() -> TestResult {
    let lane = test_lane("0.1.115")?;
    let order = names(&lane);
    let audit = position(&order, AUDIT)?;
    assert!(
        position(&order, "Save the target cache")? < audit,
        "{order:?}"
    );
    Ok(())
}

#[test]
fn the_split_root_lane_collects_clippy_inputs_without_a_separate_audit_job() -> TestResult {
    let lanes = jobs("0.1.126", "shape = 'lint-test'\n")?;
    assert!(
        lanes.iter().all(|(id, _)| id != "rust-inputs-audit"),
        "{lanes:?}"
    );
    let root = lanes
        .into_iter()
        .find(|(id, _)| id == "rust-root")
        .map(|(_, lane)| lane)
        .ok_or("no split root lane")?;
    let order = names(&root);
    let lint = step(&root, "Lint").ok_or("missing Clippy inventory in root lane")?;
    assert!(
        lint.contains("velnor-ci inputs build -- cargo-clippy clippy"),
        "{lint}"
    );
    assert!(
        position(&order, "Lint")? < position(&order, AUDIT)?,
        "{order:?}"
    );
    let older = jobs("0.1.125", "shape = 'lint-test'\n")?
        .into_iter()
        .find(|(id, _)| id == "rust-inputs-audit")
        .map(|(_, lane)| lane)
        .ok_or("no separate audit job for older helper")?;
    assert!(step(&older, "Lint").is_none(), "{older}");
    Ok(())
}

#[test]
fn the_one_job_shape_does_not_repeat_clippy() -> TestResult {
    let lane = jobs("0.1.121", "shape = \"one-job\"\n")?
        .into_iter()
        .find(|(id, _)| id == "rust")
        .map(|(_, lane)| lane)
        .ok_or("no rust job")?;
    assert_eq!(
        names(&lane).iter().filter(|name| *name == "Lint").count(),
        1
    );
    Ok(())
}

#[test]
fn archive_and_parallel_audit_jobs_collect_clippy_inputs() -> TestResult {
    for config in [
        "shape = 'groups'\n[[test_groups]]\nname = 'database'\nfilter = 'all()'\n",
        "shape = 'lint-test'\n[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\njob = 'parallel'\n",
    ] {
        let lanes = jobs("0.1.121", config)?;
        let audits: Vec<_> = lanes
            .iter()
            .filter(|(_, lane)| step(lane, AUDIT).is_some())
            .collect();
        assert!(!audits.is_empty(), "no audit job for {config}");
        for (id, lane) in audits {
            let inventory = lint_run(config, id)?;
            assert!(
                inventory.contains("velnor-ci inputs build -- cargo-clippy clippy"),
                "{id}: {inventory}"
            );
            let order = names(lane);
            assert!(
                position(&order, "Lint")? < position(&order, AUDIT)?,
                "{id}: {order:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_skipped_parallel_feature_lane_skips_its_inventory_and_audit() -> TestResult {
    let config = "shape = 'lint-test'\n[[test_lane]]\nroot = '.'\nfeatures = ['local-mode']\npackages = ['package-0']\njob = 'parallel'\n";
    let lanes = jobs("0.1.121", config)?;
    let (id, lane) = lanes
        .iter()
        .find(|(id, _)| id.starts_with("rust-lane-"))
        .ok_or("missing parallel lane")?;
    let inventory = step(lane, "Lint").ok_or("missing inventory")?;
    let audit = step(lane, AUDIT).ok_or("missing audit")?;
    for block in [inventory, audit] {
        assert!(
            block.contains("steps.test.outputs.built == ''true''"),
            "{id}: {block}"
        );
    }
    Ok(())
}

fn lint_run(config: &str, id: &str) -> Result<String, Box<dyn std::error::Error>> {
    let repo = crate::base_save::pinned("0.1.121", config)?;
    let workflow = crate::pipeline::workflow(&repo)?;
    let document = crate::yaml_tree::document(&workflow)?;
    let job = crate::test_groups::job(&document, id)?;
    Ok(crate::test_groups::run_of(job, "Lint")?.to_owned())
}

#[test]
fn grouped_inventories_keep_each_root_gate_and_shared_target() -> TestResult {
    let config = "shape = 'lint-test'\n[[workspace_groups]]\nname = 'tools'\nroots = ['tools/a', 'tools/b']\n";
    let mut repo = crate::pipeline::view(
        &["Cargo.toml", "tools/a/Cargo.toml", "tools/b/Cargo.toml"],
        Some(config.as_bytes()),
    )?;
    crate::pipeline::pin_helper(&mut repo, "0.1.121")?;
    let document = crate::yaml_tree::document(&crate::pipeline::workflow(&repo)?)?;
    let jobs = document["jobs"].as_object().ok_or("missing jobs")?;
    let (_, job) = jobs
        .iter()
        .find(|(id, _)| id.as_str() == "rust-test-tools")
        .ok_or("missing grouped test job")?;
    for (manifest, slug) in [
        ("tools/a/Cargo.toml", "tools_a"),
        ("tools/b/Cargo.toml", "tools_b"),
    ] {
        let inventory = crate::test_groups::steps(job)
            .iter()
            .find(|entry| {
                entry["name"] == "Lint"
                    && entry["run"]
                        .as_str()
                        .is_some_and(|run| run.contains(manifest))
            })
            .ok_or("missing root inventory")?;
        let condition = inventory["if"].as_str().ok_or("missing root gate")?;
        assert!(condition.contains(slug), "{manifest}: {condition}");
        let target = inventory["env"]["CARGO_TARGET_DIR"]
            .as_str()
            .or_else(|| job["env"]["CARGO_TARGET_DIR"].as_str())
            .ok_or("missing target directory")?;
        assert!(
            target.contains("target-velnor/tools"),
            "{manifest}: {target}"
        );
    }
    Ok(())
}
