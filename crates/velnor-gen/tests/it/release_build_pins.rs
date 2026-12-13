// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::GenerateError;
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_render::Rule;

use crate::facts::TestResult;
use crate::release_fixture::{APP, macho_pin, release_view};
use crate::release_unguarded::{expected_release, render_without_tools};
use crate::yaml_tree::document;

const BINARY: &str = "[[binaries]]\npackage = \"app\"\n";
const RUST: &str = "rust = { version = \"1.99.1\", mr_boxington = true }";
const NATIVE_MACOS: &str =
    "[[binaries]]\npackage = \"app\"\nplatforms = [\"macos-arm64\"]\ntarget = \"gnu\"\nmacos_runner = true\n";

fn edit(view: &mut RepoView, file: &str, from: &str, to: &str) -> TestResult {
    let path = RepoPath::new(file)?;
    let text = String::from_utf8(view.files.get(&path).cloned().unwrap_or_default())?;
    assert!(text.contains(from), "{file} lacks {from}");
    view.files.insert(path, text.replacen(from, to, 1).into_bytes());
    Ok(())
}

fn rendered(view: &RepoView) -> Result<String, Box<dyn std::error::Error>> {
    let mut files = expected_release(view)?;
    Ok(files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?)
}

#[test]
fn a_version_template_of_the_config_is_resolved_before_the_exact_pin_check() -> TestResult {
    let mut view = release_view(&[APP], Some(BINARY))?;
    edit(
        &mut view,
        "mise.toml",
        RUST,
        "rust = { version = \"{{ vars.rust_version }}\", mr_boxington = true }",
    )?;
    edit(
        &mut view,
        "mise.toml",
        "[tools]",
        "[vars]\nrust_version = \"1.99.1\"\n\n[tools]",
    )?;
    let text = rendered(&view)?;
    assert!(text.contains("rust[mr_boxington=true]@1.99.1"));
    assert!(!text.contains("vars.rust_version"));
    Ok(())
}

#[test]
fn a_singleton_version_array_is_one_pin() -> TestResult {
    let mut view = release_view(&[APP], Some(BINARY))?;
    edit(
        &mut view,
        "mise.toml",
        RUST,
        "rust = { version = [\"1.99.1\"], mr_boxington = true }",
    )?;
    assert!(rendered(&view)?.contains("rust[mr_boxington=true]@1.99.1"));
    Ok(())
}

#[test]
fn a_release_on_the_native_macos_runner_checks_no_linux_lock_row() -> TestResult {
    let mut view = release_view(&[APP], Some(NATIVE_MACOS))?;
    crate::pipeline::pin_helper(&mut view, &macho_pin())?;
    edit(
        &mut view,
        "mise.lock",
        "https://github.com/jdx/mr-boxington/releases/download/v1.30.0/mbx-x86_64-unknown-linux-gnu.tar.gz",
        "https://example.invalid/mbx",
    )?;
    let text = rendered(&view)?;
    assert!(text.contains("macos-15"));
    assert!(text.contains("platforms.macos-arm64"));
    assert!(!text.contains("example.invalid"));
    Ok(())
}

#[test]
fn a_v_prefixed_rust_pin_renders_the_bare_toolchain() -> TestResult {
    let mut view = release_view(&[APP], Some(BINARY))?;
    edit(
        &mut view,
        "mise.toml",
        RUST,
        "rust = { version = \"v1.99.1\", mr_boxington = true }",
    )?;
    let text = rendered(&view)?;
    assert!(text.contains("RUSTUP_TOOLCHAIN: '1.99.1'"));
    assert!(text.contains("rust[mr_boxington=true]@1.99.1"));
    assert!(!text.contains("v1.99.1"));
    Ok(())
}

#[test]
fn the_target_and_build_steps_of_a_job_pin_the_same_toolchain() -> TestResult {
    let view = release_view(&[APP], Some(BINARY))?;
    let yaml = document(&rendered(&view)?)?;
    let mut seen = 0;
    for (id, job) in yaml["jobs"].as_object().ok_or("no jobs")? {
        for step in job["steps"].as_array().ok_or("no steps")? {
            let name = step["name"].as_str().unwrap_or_default();
            if name.starts_with("Add the ") || name.starts_with("Build ") {
                assert_eq!(step["env"]["RUSTUP_TOOLCHAIN"], "1.99.1", "{id}: {name}");
                seen += 1;
            }
        }
    }
    assert_ne!(seen, 0);
    Ok(())
}

#[test]
fn a_plan_with_binaries_is_refused_when_no_build_tools_were_resolved() -> TestResult {
    let view = release_view(&[APP], Some(BINARY))?;
    let error = render_without_tools(&view)
        .err()
        .ok_or("a plan with binaries rendered without build tools")?;
    assert!(
        matches!(
            &error,
            GenerateError::Rules(violations)
                if violations.iter().any(|violation| violation.rule == Rule::BuildToolsMissing)
        ),
        "{error}"
    );
    Ok(())
}
