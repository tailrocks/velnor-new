// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

fn walk_files(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            walk_files(&path, found)?;
        } else {
            found.push(path);
        }
    }
    Ok(())
}

fn assert_no_private_paths(tree: &Path, private: &[PathBuf]) -> TestResult {
    let mut files = Vec::new();
    walk_files(tree, &mut files)?;
    for file in files {
        let body = fs::read(&file)?;
        for path in private {
            let needle = path.to_string_lossy().into_owned();
            assert!(
                !body
                    .windows(needle.len())
                    .any(|window| window == needle.as_bytes()),
                "{} names {}",
                file.display(),
                path.display()
            );
        }
    }
    Ok(())
}

fn assert_no_paths_in_tree(tree: &Path, needles: &[Vec<u8>]) -> TestResult {
    let mut files = Vec::new();
    walk_files(tree, &mut files)?;
    for file in files {
        let body = fs::read(&file)?;
        for needle in needles {
            assert!(
                !body
                    .windows(needle.len())
                    .any(|window| window == needle.as_slice()),
                "{} names a private value",
                file.display()
            );
        }
    }
    Ok(())
}

use super::reduced_policy::{
    DENY, command, deny_check, full_metadata, git, metadata_shape, open_policy_bundle,
    write_manifest,
};
use super::world::{TestResult, World, stderr, write};

fn private_dependency_workspace(
    sealer: &super::world::Job,
) -> Result<(std::path::PathBuf, std::path::PathBuf), Box<dyn std::error::Error>> {
    let workspace = sealer.work();
    let external = sealer.dir.join("external-lib");
    write_manifest(&external.join("Cargo.toml"), "external-lib", "", "")?;
    write(
        &external.join("src/lib.rs"),
        b"pub fn hidden() -> u8 { 7 }\n",
    )?;
    write(&external.join("LICENSE"), b"MIT\n")?;
    let repository = sealer.dir.join("private-git");
    write_manifest(&repository.join("Cargo.toml"), "private-git", "", "")?;
    write(
        &repository.join("src/lib.rs"),
        b"pub fn private() -> u8 { 9 }\n",
    )?;
    write(&repository.join("LICENSE"), b"MIT\n")?;
    git(&repository, &["init", "--quiet"])?;
    git(&repository, &["add", "."])?;
    git(&repository, &["commit", "--quiet", "--message", "init"])?;
    write(
        &workspace.join("Cargo.toml"),
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense = \"MIT\"\nrepository = \"https://private.example/org/repo\"\n\n[dependencies]\nexternal-lib = {{ path = \"../external-lib\" }}\nprivate-git = {{ git = \"file://{}\" }}\n",
            repository.display()
        )
        .as_bytes(),
    )?;
    write(
        &workspace.join("src/main.rs"),
        b"fn main() { println!(\"{}\", external_lib::hidden() + private_git::private()); }\n",
    )?;
    write(&workspace.join("deny.toml"), DENY.as_bytes())?;
    let generated = command("cargo", &workspace, &["generate-lockfile"], &sealer.cargo())?;
    assert!(generated.status.success(), "{}", stderr(&generated));
    Ok((external, repository))
}

#[test]
fn reduced_policy_closure_handles_private_path_and_git_dependencies() -> TestResult {
    let world = World::new("reduced-policy-private");
    let sealer = world.job("sealer")?;
    let policy = world.job("policy")?;
    let workspace = sealer.work();
    let (external, repository) = private_dependency_workspace(&sealer)?;
    let config = workspace.join("deny.toml");
    let mut full_verdict = Vec::new();
    deny_check(
        &workspace,
        &config,
        &sealer.cargo(),
        &[],
        &mut full_verdict,
        "full",
    )?;
    assert!(
        full_verdict[0].1,
        "the full closure must pass its policy check"
    );
    let reduced = open_policy_bundle(&world, &sealer, &policy)?;
    assert!(reduced.join("metadata.json").is_file());
    let metadata = fs::read_to_string(reduced.join("metadata.json"))?;
    let private = [sealer.work(), external.clone(), repository.clone()];
    assert_reduced_metadata(
        &metadata,
        &reduced,
        &private.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
    )?;
    assert_no_private_paths(&reduced, &private)?;
    assert_no_paths_in_tree(&reduced, &[b"https://private.example/org/repo".to_vec()])?;
    assert!(reduced.join("deps/external-lib-0.1.0/src/lib.rs").is_file());
    assert!(reduced.join("deps/private-git-0.1.0/src/lib.rs").is_file());
    assert!(reduced.join("deps/private-git-0.1.0/LICENSE").is_file());
    assert_eq!(
        fs::read(reduced.join("deps/private-git-0.1.0/src/lib.rs"))?,
        velnor_ci::handoff::STUB_BYTES
    );
    let mut reduced_verdict = Vec::new();
    let metadata_path = reduced.join("metadata.json");
    let output = deny_check(
        &reduced,
        &config,
        &policy.cargo(),
        &[
            "--metadata-path",
            metadata_path.to_str().unwrap_or_default(),
        ],
        &mut reduced_verdict,
        "reduced",
    )?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(full_verdict[0].1, reduced_verdict[0].1);
    let full_meta = full_metadata(&workspace, &sealer.cargo())?;
    let reduced_meta: serde_json::Value =
        serde_json::from_slice(&fs::read(reduced.join("metadata.json"))?)?;
    assert_eq!(metadata_shape(&full_meta), metadata_shape(&reduced_meta));
    Ok(())
}

#[test]
fn reduced_policy_refuses_license_files_that_escape_their_package() -> TestResult {
    for kind in ["parent", "absolute", "symlink"] {
        let world = World::new(&format!("reduced-license-{kind}"));
        let sealer = world.job("sealer")?;
        let workspace = sealer.work();
        let outside = sealer.dir.join("outside-license");
        write(&outside, b"MIT\n")?;
        let declared = match kind {
            "parent" => "../outside-license".to_owned(),
            "absolute" => outside.display().to_string(),
            _ => {
                std::os::unix::fs::symlink(&outside, workspace.join("link-license"))?;
                "link-license".to_owned()
            }
        };
        write(
            &workspace.join("Cargo.toml"),
            format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense-file = \"{declared}\"\n"
            )
            .as_bytes(),
        )?;
        write(&workspace.join("src/lib.rs"), b"pub fn app() {}\n")?;
        let generated = command("cargo", &workspace, &["generate-lockfile"], &sealer.cargo())?;
        assert!(generated.status.success(), "{}", stderr(&generated));
        let output = world.stage_reduced_policy(&sealer, "policy", &sealer.cargo())?;
        assert!(!output.status.success(), "{kind}: {}", stderr(&output));
        let log = stderr(&output);
        assert!(
            log.contains("license-file") && log.contains("must"),
            "{kind}: {log}"
        );
    }
    Ok(())
}

#[test]
fn reduced_policy_ignores_a_workspace_rustc_wrapper() -> TestResult {
    let world = World::new("reduced-wrapper");
    let sealer = world.job("sealer")?;
    let workspace = sealer.work();
    write(
        &workspace.join("Cargo.toml"),
        b"[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense = \"MIT\"\n",
    )?;
    write(&workspace.join("src/lib.rs"), b"pub fn app() {}\n")?;
    write(&workspace.join("LICENSE"), b"MIT\n")?;
    let generated = command("cargo", &workspace, &["generate-lockfile"], &sealer.cargo())?;
    assert!(generated.status.success(), "{}", stderr(&generated));
    let marker = sealer.dir.join("wrapper-ran");
    let wrapper = sealer.dir.join("wrapper.sh");
    write(
        &wrapper,
        format!("#!/bin/sh\ntouch '{}'\nexec \"$@\"\n", marker.display()).as_bytes(),
    )?;
    std::fs::set_permissions(
        &wrapper,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )?;
    write(
        &workspace.join(".cargo/config.toml"),
        format!("[build]\nrustc-wrapper = \"{}\"\n", wrapper.display()).as_bytes(),
    )?;
    let output = world.stage_reduced_policy(&sealer, "policy", &sealer.cargo())?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!marker.exists(), "cargo metadata ran the workspace wrapper");
    Ok(())
}

fn assert_reduced_metadata(
    metadata: &str,
    reduced: &std::path::Path,
    private: &[&std::path::Path],
) -> TestResult {
    assert!(metadata.contains(&reduced.to_string_lossy().into_owned()));
    for path in private {
        assert!(
            !metadata.contains(&path.to_string_lossy().into_owned()),
            "the reduced metadata names {}",
            path.display()
        );
    }
    let reduced_metadata: serde_json::Value = serde_json::from_str(metadata)?;
    let mut seen = Vec::new();
    for package in reduced_metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = package["name"].as_str().unwrap_or_default().to_owned();
        let manifest = std::path::Path::new(package["manifest_path"].as_str().unwrap_or_default());
        assert!(
            manifest.starts_with(reduced),
            "{name}: {}",
            manifest.display()
        );
        for target in package["targets"].as_array().into_iter().flatten() {
            let source = std::path::Path::new(target["src_path"].as_str().unwrap_or_default());
            assert!(source.starts_with(reduced), "{name}: {}", source.display());
        }
        for dependency in package["dependencies"].as_array().into_iter().flatten() {
            if let Some(path) = dependency["path"].as_str() {
                let path = std::path::Path::new(path);
                assert!(path.starts_with(reduced), "{name}: {}", path.display());
            }
        }
        seen.push(name);
    }
    assert!(seen.iter().any(|name| name == "external-lib"));
    assert!(seen.iter().any(|name| name == "private-git"));
    Ok(())
}
