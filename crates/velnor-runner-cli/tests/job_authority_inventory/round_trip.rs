// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use serde_json::Value;
use velnor_gen::{generated_with_notes, io::Cargo, io::Listing, io::view_of};
use velnor_model::{JOB_AUTHORITY_INVENTORY_PATH, JobAuthorityLimit as Limit, RepoPath};

use super::{ACCEPTED, REFUSAL, TestResult, connect};

const HELPER: &str = "0.1.111";
const REPOSITORY_MODE: [&str; 8] = [
    "--source-policy-mode",
    "repository",
    "--event",
    "pull_request",
    "--event",
    "push",
    "--event",
    "merge_group",
];

fn samples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generator/samples")
}

fn put(root: &Path, path: &str, bytes: &[u8]) -> TestResult<RepoPath> {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().ok_or("no parent")?)?;
    std::fs::write(file, bytes)?;
    Ok(RepoPath::new(path)?)
}

struct Shape {
    branches: Vec<String>,
    pull_request_branches: Vec<String>,
    jobs: Vec<(String, Vec<String>)>,
    files: Vec<String>,
}

fn quoted(values: &[String]) -> String {
    let items: Vec<String> = values.iter().map(|value| format!("\"{value}\"")).collect();
    format!("[{}]", items.join(", "))
}

fn workflows_toml(shapes: &[Shape]) -> TestResult<String> {
    let mut toml = String::new();
    for shape in shapes {
        for file in &shape.files {
            write!(
                toml,
                "\n[[workflow]]\nfile = \"{file}\"\nname = \"{file}\"\n\n[workflow.on.push]\nbranches = {}\n",
                quoted(&shape.branches)
            )?;
            if !shape.pull_request_branches.is_empty() {
                write!(
                    toml,
                    "\n[workflow.on.pull_request]\ntypes = [\"opened\"]\nbranches = {}\n",
                    quoted(&shape.pull_request_branches)
                )?;
            }
            for (id, needs) in &shape.jobs {
                write!(
                    toml,
                    "\n[[workflow.job]]\nid = \"{id}\"\nneeds = {}\npermissions = {{ contents = \"read\" }}\n\n[[workflow.job.step]]\nname = \"Run\"\nrun = \"echo ok\"\n",
                    quoted(needs)
                )?;
            }
        }
    }
    Ok(toml)
}

fn generated(shapes: &[Shape]) -> TestResult<String> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path().canonicalize()?;
    let sample = samples().join("helper-lock");
    let mut tracked = BTreeSet::new();
    for file in ["mise.toml", "mise.lock", ".velnor/rust-ci.toml"] {
        let bytes = std::fs::read(sample.join("view").join(file))?;
        tracked.insert(put(&root, file, &bytes)?);
    }
    let lock = std::fs::read_to_string(sample.join("view/.velnor/rust-ci.lock"))?;
    tracked.insert(put(
        &root,
        ".velnor/rust-ci.lock",
        lock.replace("0.1.81", HELPER).as_bytes(),
    )?);
    tracked.insert(put(
        &root,
        "Cargo.toml",
        b"[package]\nname = \"helper-sample\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
    )?);
    tracked.insert(put(&root, "src/lib.rs", b"")?);
    tracked.insert(put(
        &root,
        "Cargo.lock",
        b"version = 4\n\n[[package]]\nname = \"helper-sample\"\nversion = \"0.0.0\"\n",
    )?);
    tracked.insert(put(
        &root,
        ".velnor/workflows.toml",
        workflows_toml(shapes)?.as_bytes(),
    )?);
    let listed: Vec<String> = shapes
        .iter()
        .flat_map(|shape| &shape.files)
        .map(|file| format!(".github/workflows/{file}.yml"))
        .collect();
    tracked.insert(put(
        &root,
        ".velnor/job-authority.toml",
        format!("workflows = {}\n", quoted(&listed)).as_bytes(),
    )?);
    let metadata = std::fs::read_to_string(sample.join("cargo-metadata/Cargo.toml.json"))?
        .replace("/repo", &root.display().to_string());
    put(&root, "bin/metadata.json", metadata.as_bytes())?;
    let cargo = root.join("bin/cargo");
    std::fs::write(
        &cargo,
        format!(
            "#!/bin/sh\ncat '{}'\n",
            root.join("bin/metadata.json").display()
        ),
    )?;
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755))?;
    let (view, _) = view_of(
        &root,
        Listing {
            paths: tracked,
            ..Listing::default()
        },
        false,
        Some(&Cargo {
            executable: &cargo.display().to_string(),
            toolchain: None,
        }),
    )?;
    let (files, _) = generated_with_notes(&view)?;
    Ok(files[&JOB_AUTHORITY_INVENTORY_PATH].clone())
}

fn names(prefix: &str, count: usize, width: usize) -> Vec<String> {
    (0..count)
        .map(|index| {
            format!("{prefix}{index:04}")
                .chars()
                .chain("b".chars().cycle())
                .take(width)
                .collect()
        })
        .collect()
}

fn plain(file: &str, jobs: usize, key_bytes: usize) -> Shape {
    Shape {
        branches: vec!["main".to_owned()],
        pull_request_branches: Vec::new(),
        jobs: names("j", jobs, key_bytes)
            .into_iter()
            .map(|id| (id, Vec::new()))
            .collect(),
        files: vec![file.to_owned()],
    }
}

fn accepted(inventory: &str, label: &str) -> TestResult {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().canonicalize()?;
    let parsed: Value = serde_json::from_str(inventory)?;
    let source_sha = parsed["generator_source_sha"]
        .as_str()
        .ok_or("no source sha")?;
    let file = state.join("inventory.json");
    std::fs::write(&file, inventory)?;
    let output = connect(&state, &file, source_sha, &"d".repeat(64), &REPOSITORY_MODE)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(ACCEPTED), "{label}: {stderr}");
    assert!(!stderr.contains(REFUSAL), "{label}: {stderr}");
    Ok(())
}

#[test]
fn the_host_accepts_generated_inventories_at_the_limits_the_generator_reaches() -> TestResult {
    let refs = Limit::Refs.max();
    let text = Limit::TextBytes.max();
    let mut wide = plain("wide", 1, 5);
    wide.branches = names("b", refs, text - "refs/heads/".len());
    wide.pull_request_branches = names("p", refs, text - "refs/heads/".len());
    let mut gated = plain("gated", Limit::Needs.max(), 8);
    let earlier: Vec<String> = gated.jobs.iter().map(|(id, _)| id.clone()).collect();
    gated.jobs.push(("last".to_owned(), earlier));
    let many: Vec<Shape> = names("w", Limit::Workflows.max(), 6)
        .iter()
        .map(|file| plain(file, 1, Limit::JobKeyBytes.max()))
        .collect();
    let long_path = plain(&"f".repeat(text - ".github/workflows/.yml".len()), 1, 5);
    let cases: [(&str, Vec<Shape>); 4] = [
        ("refs and ref text", vec![wide]),
        ("needs", vec![gated]),
        ("workflows and job keys", many),
        ("path text", vec![long_path]),
    ];
    for (label, shapes) in cases {
        accepted(&generated(&shapes)?, label)?;
    }
    Ok(())
}

fn fat(pads: &[usize], key_pad: usize) -> Shape {
    let mut shape = plain("fat", 7, 5);
    shape.branches = pads
        .iter()
        .enumerate()
        .map(|(index, pad)| format!("{index:03}{}", "b".repeat(*pad)))
        .collect();
    shape.jobs[0].0.push_str(&"k".repeat(key_pad));
    shape
}

#[test]
fn the_host_reads_an_inventory_of_exactly_the_byte_limit_and_refuses_one_byte_more() -> TestResult {
    let edge = Limit::InventoryBytes.max();
    let refs = Limit::Refs.max();
    let jobs = 7;
    let missing = edge - generated(&[fat(&vec![0; refs], 0)])?.len();
    let (each, rest) = (missing / (refs * jobs), missing % (refs * jobs));
    let pads: Vec<usize> = (0..refs)
        .map(|index| each + usize::from(index < rest / jobs))
        .collect();
    let inventory = generated(&[fat(&pads, rest % jobs)])?;
    assert_eq!(inventory.len(), edge);
    accepted(&inventory, "the byte limit")?;
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().canonicalize()?;
    let file = state.join("inventory.json");
    std::fs::write(&file, format!("{inventory} "))?;
    let source_sha = serde_json::from_str::<Value>(&inventory)?["generator_source_sha"]
        .as_str()
        .ok_or("no source sha")?
        .to_owned();
    let output = connect(
        &state,
        &file,
        &source_sha,
        &"d".repeat(64),
        &REPOSITORY_MODE,
    )?;
    assert!(String::from_utf8_lossy(&output.stderr).contains(REFUSAL));
    Ok(())
}
