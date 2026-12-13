// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};

use crate::facts::TestResult;
use crate::release_fixture::{APP, jobs, pin_at_least, release_view, steps};
use crate::release_mise_isolation::family_view;
use crate::release_unguarded::expected_release;
use crate::yaml_tree::{Node, parse};

const BINARY: &str = "[[binaries]]\npackage = \"app\"\n";
const LINUX_X64: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
const DECOY: &str = "[[tools.mr-boxington]]\nversion = \"1.30.0\"\nspecifiers = [\"v1.30.0\"]\nos = [\"macos\"]\n\n[tools.mr-boxington.\"platforms.macos-arm64\"]\nchecksum = \"sha256:abcd\"\nurl = \"https://example.invalid/mbx\"\n\n";
const X64_SUM: &str = "2222222222222222222222222222222222222222222222222222222222222222";

fn rendered(view: &RepoView) -> Result<String, Box<dyn std::error::Error>> {
    let mut files = expected_release(view)?;
    Ok(files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?)
}

fn edit(view: &mut RepoView, file: &str, change: impl Fn(&str) -> String) -> TestResult {
    let path = RepoPath::new(file)?;
    let text = String::from_utf8(view.files.get(&path).cloned().unwrap_or_default())?;
    view.files.insert(path, change(&text).into_bytes());
    Ok(())
}

#[test]
fn the_release_install_step_reads_no_host_or_parent_mise_config() -> TestResult {
    let view = release_view(&[APP], Some(BINARY))?;
    let tree = parse(&rendered(&view)?)?;
    let mut checked = 0;
    for (id, job) in jobs(&tree)? {
        for step in steps(job) {
            if step.get("name").and_then(Node::text) != Some("Install the build tools") {
                continue;
            }
            let env = |name: &str| step.at(&["env", name]).and_then(Node::text);
            let empty = "${{ runner.temp }}/mise-release/empty.toml";
            assert_eq!(env("MISE_GLOBAL_CONFIG_FILE"), Some(empty), "{id}");
            assert_eq!(env("MISE_SYSTEM_CONFIG_FILE"), Some(empty), "{id}");
            assert_eq!(
                env("MISE_CEILING_PATHS"),
                Some("${{ runner.temp }}"),
                "{id}"
            );
            checked += 1;
        }
    }
    assert_ne!(checked, 0);
    Ok(())
}

#[test]
fn release_build_jobs_never_auto_install_outside_the_lock() -> TestResult {
    let mut checked = 0;
    for view in [release_view(&[APP], Some(BINARY))?, family_view()?] {
        let tree = parse(&rendered(&view)?)?;
        for (id, job) in jobs(&tree)? {
            if id.starts_with("build-") || id == "family-versions" {
                assert_eq!(
                    job.at(&["env", "MISE_AUTO_INSTALL"]).and_then(Node::text),
                    Some("0"),
                    "{id}"
                );
                checked += 1;
            }
        }
    }
    assert_ne!(checked, 0);
    Ok(())
}

#[test]
fn a_release_without_a_consuming_job_needs_no_build_tool_pins() -> TestResult {
    let mut view = release_view(&[APP], Some(""))?;
    pin_at_least(&mut view, "0.1.109")?;
    edit(&mut view, ".velnor/rust-ci.toml", |text| {
        format!("{text}\n[cache]\nmbx = false\n")
    })?;
    edit(&mut view, "mise.toml", |_| {
        "[tools]\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n\"aqua:release-plz/release-plz\" = \"0.4.3\"\n".to_owned()
    })?;
    expected_release(&view)?;
    Ok(())
}

#[test]
fn a_platform_split_lock_renders_the_row_of_the_requested_runner() -> TestResult {
    let mut view = release_view(&[APP], Some(LINUX_X64))?;
    edit(&mut view, "mise.lock", |text| {
        let own = text.replacen(
            "specifiers = [\"v1.30.0\"]\n",
            "specifiers = [\"v1.30.0\"]\nos = [\"linux\"]\n",
            1,
        );
        format!("{DECOY}{own}")
    })?;
    assert!(rendered(&view)?.contains(&format!("sha256:{X64_SUM}")));
    Ok(())
}
