// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, ImageError, expected_files};
use velnor_model::{RepoPath, RepoView};

use crate::facts::TestResult;
use crate::image_workflow::{edited, sample};
use crate::tool_lock_edit::{append_lock_rows, rekey_lock};

fn plain_with(
    change: impl FnOnce(String) -> String,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    edited("image-plain", change)
}

#[test]
fn two_images_cannot_share_a_registry_repository_or_a_release_tag_family() -> TestResult {
    let second = |name: &str, repository: &str| {
        format!(
            "\n[[image]]\nname = \"{name}\"\nbins = [\"plain-svc\"]\npublish_runner = \"ubuntu-26.04-scale-set-publish\"\n\n[[image.registry]]\nhost = \"docker.io\"\nrepository = \"{repository}\"\nusername = \"secrets.DOCKERHUB_USERNAME\"\ntoken = \"secrets.DOCKERHUB_TOKEN\"\n"
        )
    };
    let shared = plain_with(|text| format!("{text}{}", second("other-svc", "acme/plain-svc")))?;
    assert!(matches!(
        expected_files(&shared),
        Err(GenerateError::Image(ImageError::RegistryShared { .. }))
    ));
    let overlapping = plain_with(|text| format!("{text}{}", second("plain-svc-v2", "acme/other")))?;
    assert!(matches!(
        expected_files(&overlapping),
        Err(GenerateError::Image(ImageError::TagFamilies { .. }))
    ));
    let distinct = plain_with(|text| format!("{text}{}", second("other-svc", "acme/other")))?;
    assert!(expected_files(&distinct).is_ok());
    Ok(())
}

#[test]
fn a_default_branch_that_is_not_an_image_tag_is_refused() -> TestResult {
    let view = plain_with(|text| {
        text.replace(
            "default_branch = \"main\"",
            "default_branch = \"release/stable\"",
        )
    })?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::BranchTag { .. }))
    ));
    Ok(())
}

#[test]
fn the_sysroot_lock_and_a_custom_profile_must_exist() -> TestResult {
    let mut view = sample("image-workspace")?;
    let lock = RepoPath::new(".velnor/image-sysroot.lock")?;
    view.files.remove(&lock);
    view.tracked_paths.remove(&lock);
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::SysrootLockMissing { .. }))
    ));
    let mut view = plain_with(|text| {
        text.replace(
            "pr_build = \"always\"",
            "pr_build = \"always\"\nprofile = \"fast\"",
        )
    })?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::ProfileUndefined { .. }))
    ));
    let manifest = RepoPath::new("Cargo.toml")?;
    let text = String::from_utf8(view.files.remove(&manifest).ok_or("no manifest")?)?;
    view.files.insert(
        manifest,
        format!("{text}\n[profile.fast]\ninherits = \"release\"\n").into_bytes(),
    );
    assert!(expected_files(&view).is_ok());
    let manifest = RepoPath::new("Cargo.toml")?;
    let text = String::from_utf8(view.files.remove(&manifest).ok_or("no manifest")?)?;
    view.files.insert(
        manifest,
        text.replace("[profile.fast]", "[ profile.fast ] # built for images")
            .into_bytes(),
    );
    assert!(expected_files(&view).is_ok());
    Ok(())
}

#[test]
fn a_tool_pinned_only_for_another_operating_system_does_not_count() -> TestResult {
    let mut view = sample("image-plain")?;
    let path = RepoPath::new("mise.toml")?;
    let text = String::from_utf8(view.files.remove(&path).ok_or("no mise.toml")?)?;
    view.files.insert(
        path,
        text.replace(
            "zig = \"0.17.1\"",
            "zig = { version = \"0.17.1\", os = [\"macos\"] }",
        )
        .into_bytes(),
    );
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::ToolMissing {
            tool: "zig",
            ..
        }))
    ));
    Ok(())
}

fn with_zig_pin(
    replacement: &str,
    rekey: Option<&str>,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = sample("image-plain")?;
    let path = RepoPath::new("mise.toml")?;
    let text = String::from_utf8(view.files.remove(&path).ok_or("no mise.toml")?)?;
    view.files.insert(
        path,
        text.replace("zig = \"0.17.1\"", replacement).into_bytes(),
    );
    if let Some(key) = rekey {
        rekey_lock(&mut view, "tools.zig", &format!("tools.\"{key}\""))?;
    }
    Ok(view)
}

#[test]
fn a_key_that_only_ends_in_the_tool_name_is_not_the_tool_of_an_image() -> TestResult {
    assert!(matches!(
        expected_files(&with_zig_pin(
            "\"github:acme/zig\" = \"0.17.1\"",
            Some("github:acme/zig")
        )?),
        Err(GenerateError::Image(ImageError::ToolKeyNotAccepted {
            tool: "zig",
            keys: &["zig", "core:zig"],
            ..
        }))
    ));
    Ok(())
}

#[test]
fn a_cargo_zigbuild_key_other_than_the_accepted_one_is_refused() -> TestResult {
    let mut view = sample("image-plain")?;
    let path = RepoPath::new("mise.toml")?;
    let text = String::from_utf8(view.files.remove(&path).ok_or("no mise.toml")?)?;
    view.files.insert(
        path,
        text.replace(
            "\"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\"",
            "\"github:acme/cargo-zigbuild\" = \"0.24.1\"",
        )
        .into_bytes(),
    );
    rekey_lock(
        &mut view,
        "tools.\"aqua:rust-cross/cargo-zigbuild\"",
        "tools.\"github:acme/cargo-zigbuild\"",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::ToolKeyNotAccepted {
            tool: "cargo-zigbuild",
            keys: &["aqua:rust-cross/cargo-zigbuild"],
            ..
        }))
    ));
    Ok(())
}

#[test]
fn a_lone_core_zig_key_is_the_zig_of_an_image() -> TestResult {
    let view = with_zig_pin("\"core:zig\" = \"0.17.1\"", Some("core:zig"))?;
    assert!(expected_files(&view).is_ok());
    Ok(())
}

#[test]
fn two_keys_naming_the_tool_of_an_image_are_refused() -> TestResult {
    let mut view = with_zig_pin("zig = \"0.17.1\"\n\"core:zig\" = \"0.17.1\"", None)?;
    append_lock_rows(&mut view, "core:zig", "0.17.1")?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::ToolRepeated {
            tool: "zig",
            ..
        }))
    ));
    Ok(())
}

#[test]
fn the_dockerfile_must_be_tracked_and_the_runner_must_be_linux() -> TestResult {
    let mut view = sample("image-plain")?;
    let dockerfile = RepoPath::new("Dockerfile")?;
    view.files.remove(&dockerfile);
    view.tracked_paths.remove(&dockerfile);
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::DockerfileMissing { .. }))
    ));
    let mut view = plain_with(|text| {
        text.replace(
            "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\nfork_runner = \"ubuntu-26.04\"",
            "runner = \"macos-15\"\nhosted = true",
        )
    })?;
    crate::image_runner_gate::with_macos_digest(&mut view)?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
    ));
    let arm = plain_with(|text| {
        text.replace(
            "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\nfork_runner = \"ubuntu-26.04\"",
            "runner = \"ubuntu-26.04-arm\"\nhosted = true",
        )
    })?;
    assert!(matches!(
        expected_files(&arm),
        Err(GenerateError::Image(ImageError::NotLinuxRunner { .. }))
    ));
    Ok(())
}

#[test]
fn a_tool_pin_must_apply_on_the_runner_platform_the_way_mise_decides() -> TestResult {
    let pinned = |filter: &str| -> Result<RepoView, Box<dyn std::error::Error>> {
        let mut view = sample("image-plain")?;
        let path = RepoPath::new("mise.toml")?;
        let text = String::from_utf8(view.files.remove(&path).ok_or("no mise.toml")?)?;
        view.files.insert(
            path,
            text.replace(
                "zig = \"0.17.1\"",
                &format!("zig = {{ version = \"0.17.1\", os = [\"{filter}\"] }}"),
            )
            .into_bytes(),
        );
        Ok(view)
    };
    assert!(matches!(
        expected_files(&pinned("linux/arm64")?),
        Err(GenerateError::Image(ImageError::ToolMissing {
            tool: "zig",
            ..
        }))
    ));
    assert!(expected_files(&pinned("unix")?).is_ok());
    assert!(expected_files(&pinned("linux/x64")?).is_ok());
    Ok(())
}

#[test]
fn a_tracked_file_at_an_ancestor_of_the_stage_directory_is_refused() -> TestResult {
    let mut view = crate::image_workflow::edited("image-plain", |text| {
        text.replace(
            "name = \"plain-svc\"\n",
            "name = \"plain-svc\"\nstage = \"assets/dist\"\n",
        )
    })?;
    assert!(expected_files(&view).is_ok());
    view.tracked_paths
        .insert(velnor_model::RepoPath::new("assets")?);
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Image(ImageError::StageTracked { .. }))
    ));
    Ok(())
}
