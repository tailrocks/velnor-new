// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::GenerateError;
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath};
use velnor_rust::{DetectError, LOCK_PATH};

use crate::release_fixture::{
    APP, LOCK, RELEASE_HELPER_FLOOR, TOOLS, ZIGBUILD_REQUESTS, executed, INSTALL_STEP, jobs, release_view, steps, uses,
};
use crate::release_unguarded::expected_release;
use crate::release_yml_family::{FAMILY, release_plz};
use crate::yaml_tree::{Node, parse};

type TestResult = Result<(), Box<dyn Error>>;

const MISE_ACTION: &str = "jdx/mise-action@";
const MBX_MISE: &str = "[tools]\nzig = \"0.17.1\"\n\"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\"\nrust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n\"aqua:release-plz/release-plz\" = \"0.4.3\"\n\n[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n";
const UNDECLARED_MISE: &str = "[tools]\nrust = \"1.99.1\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n\"aqua:release-plz/release-plz\" = \"0.4.3\"\n";

fn release_yml(mise: Option<&str>, config: Option<&[u8]>) -> Result<Node, Box<dyn Error>> {
    let target = if config.is_some() {
        "target = \"gnu\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\n"
    } else {
        ""
    };
    let mut view = release_view(&[APP], Some(&format!("[[binaries]]\npackage = \"app\"\n{target}")))?;
    if let Some(text) = mise {
        view.files
            .insert(RepoPath::new("mise.toml")?, text.as_bytes().to_vec());
    }
    if let Some(bytes) = config {
        view.files
            .insert(RepoPath::new(".velnor/rust-ci.toml")?, bytes.to_vec());
        // `[cache] mbx` needs the helper that reads it.
        crate::pipeline::pin_helper(&mut view, RELEASE_HELPER_FLOOR)?;
    }
    let mut files = expected_release(&view)?;
    let text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    Ok(parse(&text)?)
}

fn run(step: &Node) -> &str {
    step.get("run").and_then(Node::text).unwrap_or_default()
}

fn is_mise(step: &Node) -> bool {
    uses(step).is_some_and(|used| used.starts_with(MISE_ACTION))
}

fn mise_binary_only(step: &Node) -> bool {
    let input = |name: &str| step.at(&["with", name]).and_then(Node::text);
    ["install", "cache", "env", "export_path", "add_shims_to_path"]
        .iter()
        .all(|name| input(name) == Some("false"))
        && input("working_directory") == Some("${{ runner.temp }}")
        && input("install_args").is_none()
}

#[test]
fn mbx_build_installs_the_pinned_mbx_tools_before_cargo() -> TestResult {
    let tree = release_yml(Some(MBX_MISE), None)?;
    let builds: Vec<(&str, &Node)> = jobs(&tree)?
        .into_iter()
        .filter(|(id, _)| id.starts_with("build-"))
        .collect();
    assert!(!builds.is_empty(), "no build job rendered");
    for (id, job) in builds {
        let all = steps(job);
        let binary = all
            .iter()
            .position(is_mise)
            .ok_or_else(|| format!("{id}: no mise install step"))?;
        assert!(mise_binary_only(&all[binary]), "{id}");
        let tools = all
            .iter()
            .position(|step| run(step) == INSTALL_STEP)
            .ok_or_else(|| format!("{id}: no isolated tools install"))?;
        let build = all
            .iter()
            .position(|step| run(step).contains("-- cargo "))
            .ok_or_else(|| format!("{id}: no cargo build step"))?;
        assert!(binary < tools && tools < build, "{id}");
        assert!(run(&all[build]).starts_with(&executed(ZIGBUILD_REQUESTS, "cargo ")), "{id}");
        for step in all {
            let text = run(step);
            assert!(
                !text.contains("/.cargo/bin/cargo") && !text.contains("rustup run"),
                "{id}: bypasses the mise wrapper: {text}"
            );
        }
    }
    Ok(())
}

#[test]
fn undeclared_build_installs_the_pinned_rust_alone() -> TestResult {
    let tree = release_yml(Some(UNDECLARED_MISE), Some(b"[cache]\nmbx = false\n"))?;
    let mut builds = 0;
    for (id, job) in jobs(&tree)? {
        if !id.starts_with("build-") {
            continue;
        }
        builds += 1;
        let all = steps(job);
        assert!(all.iter().filter(|step| is_mise(step)).all(mise_binary_only), "{id}");
        assert!(all.iter().any(|step| run(step) == INSTALL_STEP), "{id}");
    }
    assert_ne!(builds, 0);
    Ok(())
}

#[test]
fn a_wrapper_that_is_not_the_exact_mbx_command_is_refused_under_the_opt_out() -> TestResult {
    for command in ["./bin/mbx", "/tmp/evil/mbx", "mbx --x", "mbx"] {
        let mise = format!("{UNDECLARED_MISE}\n[wrappers.cargo]\ncommand = \"{command}\"\n");
        let error = release_yml(Some(&mise), Some(b"[cache]\nmbx = false\n"))
            .err()
            .ok_or_else(|| format!("{command}: rendered"))?;
        assert!(
            matches!(
                error.downcast_ref::<GenerateError>(),
                Some(GenerateError::Detect(DetectError::Invalid { path, .. }))
                    if path.as_str() == "mise.toml"
            ),
            "{command}: {error}"
        );
    }
    Ok(())
}

fn family_yml() -> Result<Node, Box<dyn Error>> {
    let mut view = release_view(&[APP, TOOLS], Some(FAMILY))?;
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", RELEASE_HELPER_FLOOR).into_bytes());
    view.files.insert(
        RepoPath::new("release-plz.toml")?,
        release_plz(&APP, false).into_bytes(),
    );
    view.files.insert(
        RepoPath::new("tools/release-plz.toml")?,
        release_plz(&TOOLS, false).into_bytes(),
    );
    view.files
        .insert(RepoPath::new("mise.toml")?, MBX_MISE.as_bytes().to_vec());
    let mut files = expected_release(&view)?;
    let text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    Ok(parse(&text)?)
}

/// Release builds always use a fresh private mbx store; never shared, never restored.
fn assert_private_before_cargo(tree: &Node, expect: &[&str]) -> TestResult {
    let mut seen = Vec::new();
    for (id, job) in jobs(tree)? {
        let all = steps(job);
        let Some(first) = all
            .iter()
            .position(|step| is_mise(step) || run(step).contains("-- cargo "))
        else {
            continue;
        };
        seen.push(id);
        let private = all
            .iter()
            .position(|step| step.get("name").and_then(Node::text) == Some("Private mbx store"))
            .ok_or_else(|| format!("{id}: no private mbx store step"))?;
        assert!(
            private < first,
            "{id}: the private store comes after cargo or mise"
        );
        let text = run(&all[private]);
        assert_eq!(
            text,
            format!("echo \"MBX_CACHE_DIR=$RUNNER_TEMP/mbx-release-{id}\" >> \"$GITHUB_ENV\""),
            "{id}: not a job-private store"
        );
    }
    for id in expect {
        assert!(seen.contains(id), "{id} was not checked, saw {seen:?}");
    }
    Ok(())
}

#[test]
fn every_cargo_job_makes_a_fresh_private_store_first() -> TestResult {
    assert_private_before_cargo(
        &release_yml(Some(MBX_MISE), None)?,
        &["build-app-linux-x64"],
    )?;
    assert_private_before_cargo(
        &family_yml()?,
        &[
            "family-versions",
            "build-app-linux-x64",
            "build-tools-linux-x64",
        ],
    )
}

#[test]
fn no_release_job_shares_restores_or_saves_an_mbx_store() -> TestResult {
    for tree in [release_yml(Some(MBX_MISE), None)?, family_yml()?] {
        for (id, job) in jobs(&tree)? {
            for step in steps(job) {
                let used = uses(step).unwrap_or_default();
                assert!(
                    !used.starts_with("actions/cache") && !used.contains("mbx"),
                    "{id}: restores or saves a cache: {used}"
                );
                let text = format!("{step:?}");
                for banned in ["MBX_REMOTE", "VELNOR_MBX", "mbx_shared_store", "mbx-store"] {
                    assert!(!text.contains(banned), "{id}: mentions {banned}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn undeclared_release_sets_no_mbx_store() -> TestResult {
    let tree = release_yml(Some(UNDECLARED_MISE), Some(b"[cache]\nmbx = false\n"))?;
    for (id, job) in jobs(&tree)? {
        for step in steps(job) {
            assert!(!run(step).contains("MBX_CACHE_DIR"), "{id}");
        }
    }
    Ok(())
}
