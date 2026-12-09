// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{VERSION, mise_steps};
use crate::facts::TestResult;
use crate::image_workflow::{image, jobs, sample, steps};
use crate::pipeline::{view, workflow};
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{
    JOB_AUTHORITY_CONFIG_PATH, MISE_VERSION_PATH, RepoPath, UnknownMiseVersion, WORKFLOW_PATH,
};

#[test]
fn a_tracked_mise_version_selects_a_reviewed_binary_and_its_cache_keys() -> TestResult {
    let mut repo = view(
        &["Cargo.toml"],
        Some(b"runner = 'ubuntu-26.04'\nhosted = true\n"),
    )?;
    repo.files.insert(
        JOB_AUTHORITY_CONFIG_PATH,
        b"workflows = ['.github/workflows/ci.yml']\n".to_vec(),
    );
    let baseline = expected_files(&repo)?;
    repo.tracked_paths.insert(MISE_VERSION_PATH);
    assert!(velnor_rust::wanted_files(&repo.tracked_paths).contains(&MISE_VERSION_PATH));
    repo.files
        .insert(MISE_VERSION_PATH, VERSION.as_bytes().to_vec());
    assert_eq!(expected_files(&repo)?, baseline);

    let new = "2026.12.0";
    let linux_x64 = "b917962e5d89fb23b9b7ae313bcae836b8270f52a8627b2c62451bb36db0615c";
    let macos_x64 = "da4db397510e1845d1649798c327475a94e8fac0424a6e02d1841362161cf571";
    let macos_arm64 = "0236d4bd4865644b7979679e3c930c45ff8b548635b8d68da07f2e2c282afabd";
    repo.files
        .insert(MISE_VERSION_PATH, format!("{new}\n").into_bytes());
    let rendered = expected_files(&repo)?;
    let ci = rendered.get(&WORKFLOW_PATH).ok_or("no CI workflow")?;
    assert!(ci.contains("-mise2026.12.0-") && !ci.contains("-mise2026.11.10-"));
    let installations = mise_steps(ci)?;
    assert_ne!(installations.len(), 0);
    for (_, with) in installations {
        assert_eq!(with["version"], new);
        assert_eq!(with["sha256"], linux_x64);
    }

    let mut abstract_runner = view(&["Cargo.toml"], Some(b"runner = 'velnor-box'\n"))?;
    abstract_runner.tracked_paths.insert(MISE_VERSION_PATH);
    abstract_runner
        .files
        .insert(MISE_VERSION_PATH, new.as_bytes().to_vec());
    let installations = mise_steps(&workflow(&abstract_runner)?)?;
    assert_ne!(installations.len(), 0);
    for (_, with) in installations {
        assert_eq!(with["version"], new);
        let digest = with["sha256"].as_str().ok_or("missing SHA-256 selection")?;
        assert!(digest.contains(macos_x64) && digest.contains(macos_arm64));
        assert!(!digest.contains(linux_x64));
    }

    repo.files.insert(MISE_VERSION_PATH, b"latest".to_vec());
    assert!(matches!(
        expected_files(&repo),
        Err(GenerateError::MiseVersion(UnknownMiseVersion(version))) if version == "latest"
    ));
    Ok(())
}

#[test]
fn image_workflow_keeps_shared_sources_key_and_tracks_mise_installer_version() -> TestResult {
    let version = "2026.12.5";
    let image_path = RepoPath::new(".github/workflows/image.yml")?;
    let sources_key = concat!(
        "velnor-src-${{ runner.os }}-${{ runner.arch }}-",
        "all.roots-${{ steps.sources_locks.outputs.hash }}"
    );
    for (pinned, expected_version) in [(true, version), (false, velnor_model::MISE_VERSION)] {
        let mut repo = sample("image-plain")?;
        if pinned {
            repo.tracked_paths.insert(MISE_VERSION_PATH);
            repo.files
                .insert(MISE_VERSION_PATH, format!("{version}\n").into_bytes());
        }
        let rendered = expected_files(&repo)?;
        let text = rendered.get(&image_path).ok_or("no image workflow")?;
        let workflow = image(&repo)?;
        let cache_keys: Vec<&str> = jobs(&workflow)?
            .values()
            .flat_map(steps)
            .filter(|step| {
                step["uses"]
                    .as_str()
                    .is_some_and(|action| action.starts_with("actions/cache/restore@"))
            })
            .filter_map(|step| step["with"]["key"].as_str())
            .collect();
        assert_eq!(cache_keys, [sources_key]);
        let installations = mise_steps(text)?;
        assert_ne!(installations.len(), 0);
        for (_, with) in installations {
            assert_eq!(with["version"], expected_version);
        }
    }
    Ok(())
}
