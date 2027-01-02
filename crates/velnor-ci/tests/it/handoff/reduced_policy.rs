// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use super::world::{TestResult, World, recipients, stderr, write};

pub(super) const DENY: &str = "[bans]\nwildcards = \"allow\"\n\n[licenses]\nallow = [\"MIT\"]\n";

fn clean_command(program: &str, cwd: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    for (key, _) in std::env::vars() {
        if key.starts_with("MISE_") || key.starts_with("__MISE_") {
            command.env_remove(key);
        }
    }
    command
}

pub(super) fn command(
    program: &str,
    cwd: &Path,
    args: &[&str],
    cargo_home: &Path,
) -> Result<Output, Box<dyn Error>> {
    let mut command = clean_command(program, cwd);
    command.env("CARGO_HOME", cargo_home).args(args);
    Ok(command.output()?)
}

pub(super) fn git(cwd: &Path, args: &[&str]) -> TestResult {
    let output = command(
        "git",
        cwd,
        &[
            &["-c", "user.name=test", "-c", "user.email=test@example.com"],
            args,
        ]
        .concat(),
        cwd,
    )?;
    assert!(output.status.success(), "git {args:?}: {}", stderr(&output));
    Ok(())
}

pub(super) fn write_manifest(path: &Path, name: &str, extra: &str, body: &str) -> TestResult {
    write(
        path,
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense = \"MIT\"\n{extra}\n{body}"
        )
        .as_bytes(),
    )
}

fn fill_workspace(workspace: &Path) -> TestResult {
    write(
        &workspace.join("Cargo.toml"),
        b"[workspace]\nmembers = [\"app\", \"crates/libdep\", \"crates/bindep\", \"crates/custom\"]\nresolver = \"2\"\n",
    )?;
    write(&workspace.join("deny.toml"), DENY.as_bytes())?;
    write_manifest(
        &workspace.join("app/Cargo.toml"),
        "app",
        "[dependencies]\nlibdep = { path = \"../crates/libdep\" }\ncustom = { path = \"../crates/custom\" }\n",
        "",
    )?;
    write(
        &workspace.join("app/src/lib.rs"),
        b"pub fn app() -> u32 { libdep::value() }\n",
    )?;
    write_manifest(
        &workspace.join("crates/libdep/Cargo.toml"),
        "libdep",
        "",
        "",
    )?;
    write(
        &workspace.join("crates/libdep/src/lib.rs"),
        b"pub fn value() -> u32 { 42 }\n",
    )?;
    write(&workspace.join("crates/libdep/LICENSE"), b"MIT\n")?;
    write_manifest(
        &workspace.join("crates/bindep/Cargo.toml"),
        "bindep",
        "",
        "",
    )?;
    write(
        &workspace.join("crates/bindep/src/main.rs"),
        b"fn main() { println!(\"bindep\"); }\n",
    )?;
    write(&workspace.join("crates/bindep/COPYING"), b"MIT\n")?;
    write(
        &workspace.join("crates/custom/Cargo.toml"),
        b"[package]\nname = \"custom\"\nversion = \"0.1.0\"\nedition = \"2021\"\nlicense = \"MIT\"\n\n[lib]\npath = \"lib/entry.rs\"\n\n[[bin]]\nname = \"custom-tool\"\npath = \"bin/run.rs\"\n",
    )?;
    write(
        &workspace.join("crates/custom/lib/entry.rs"),
        b"pub fn custom() -> u8 { 1 }\n",
    )?;
    write(
        &workspace.join("crates/custom/bin/run.rs"),
        b"fn main() {}\n",
    )?;
    write(&workspace.join("crates/custom/LICENSE"), b"MIT\n")?;
    Ok(())
}

pub(super) fn metadata_shape(metadata: &serde_json::Value) -> Vec<String> {
    let mut shape = Vec::new();
    for package in metadata["packages"].as_array().into_iter().flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        let version = package["version"].as_str().unwrap_or_default();
        let mut dependencies: Vec<String> = package["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|dependency| {
                format!(
                    "{}:{}:{}",
                    dependency["name"].as_str().unwrap_or_default(),
                    dependency["req"].as_str().unwrap_or_default(),
                    dependency["kind"].as_str().unwrap_or("normal")
                )
            })
            .collect();
        dependencies.sort();
        let mut targets: Vec<String> = package["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|target| {
                let kinds: Vec<&str> = target["kind"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(serde_json::Value::as_str)
                    .collect();
                format!(
                    "{}:{}",
                    target["name"].as_str().unwrap_or_default(),
                    kinds.join("+")
                )
            })
            .collect();
        targets.sort();
        shape.push(format!(
            "{name}@{version} deps=[{}] targets=[{}]",
            dependencies.join(","),
            targets.join(",")
        ));
    }
    shape.sort();
    shape
}

pub(super) fn full_metadata(
    workspace: &Path,
    cargo_home: &Path,
) -> Result<serde_json::Value, Box<dyn Error>> {
    let output = command(
        "cargo",
        workspace,
        &["metadata", "--locked", "--offline", "--format-version", "1"],
        cargo_home,
    )?;
    assert!(
        output.status.success(),
        "cargo metadata: {}",
        stderr(&output)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

pub(super) fn deny_check(
    closure: &Path,
    config: &Path,
    cargo_home: &Path,
    extra: &[&str],
    verdict: &mut Vec<(String, bool)>,
    label: &str,
) -> Result<Output, Box<dyn Error>> {
    let manifest = closure.join("Cargo.toml");
    let mut args = vec!["--manifest-path", manifest.to_str().unwrap_or_default()];
    let config_text = config.to_str().unwrap_or_default().to_owned();
    args.extend(["--config", &config_text, "--offline", "--locked"]);
    args.extend(extra);
    args.extend(["check", "bans", "licenses"]);
    let mut command = clean_command("cargo-deny", closure);
    let output = command.env("CARGO_HOME", cargo_home).args(&args).output()?;
    let log = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        stderr(&output)
    );
    if label != "broken" {
        assert!(
            !log.contains("no targets specified in the manifest"),
            "{label}: {log}"
        );
    }
    verdict.push((label.to_owned(), output.status.success()));
    Ok(output)
}

pub(super) fn open_policy_bundle(
    world: &World,
    sealer: &super::world::Job,
    policy: &super::world::Job,
) -> Result<PathBuf, Box<dyn Error>> {
    let staged = world.stage_reduced_policy(sealer, "policy", &sealer.cargo())?;
    assert!(staged.status.success(), "{}", stderr(&staged));
    world.keygen(policy)?;
    let seal_output = world.seal(sealer, &recipients(&[("policy", "policy", 30, &[])]), &[])?;
    assert!(seal_output.status.success(), "{}", stderr(&seal_output));
    let opened = world.open(policy, "policy", &[])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    Ok(policy.cargo().join("velnor-policy-closure"))
}

fn assert_reduced_targets(reduced: &Path) -> TestResult {
    assert!(reduced.join("Cargo.toml").is_file());
    assert!(reduced.join("Cargo.lock").is_file());
    assert!(reduced.join("crates/libdep/LICENSE").is_file());
    assert!(reduced.join("crates/bindep/COPYING").is_file());
    for target in [
        "crates/libdep/src/lib.rs",
        "crates/bindep/src/main.rs",
        "app/src/lib.rs",
        "crates/custom/lib/entry.rs",
        "crates/custom/bin/run.rs",
    ] {
        assert_eq!(
            fs::read(reduced.join(target))?,
            velnor_ci::handoff::STUB_BYTES,
            "{target}"
        );
    }
    Ok(())
}

#[test]
fn reduced_policy_closure_stubs_implicit_workspace_targets() -> TestResult {
    let world = World::new("reduced-policy-workspace");
    let sealer = world.job("sealer")?;
    let policy = world.job("policy")?;
    let workspace = sealer.work();
    fill_workspace(&workspace)?;
    let lock = command(
        "cargo",
        &workspace,
        &["generate-lockfile", "--offline"],
        &sealer.cargo(),
    )?;
    assert!(lock.status.success(), "{}", stderr(&lock));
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
    assert_reduced_targets(&reduced)?;
    let full_meta = full_metadata(&workspace, &sealer.cargo())?;
    let reduced_meta: serde_json::Value =
        serde_json::from_slice(&fs::read(reduced.join("metadata.json"))?)?;
    assert_eq!(metadata_shape(&full_meta), metadata_shape(&reduced_meta));
    let mut reduced_verdict = Vec::new();
    let output = deny_check(
        &reduced,
        &config,
        &policy.cargo(),
        &[],
        &mut reduced_verdict,
        "reduced",
    )?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert_disallowed_license_and_missing_stub(
        &workspace,
        &reduced,
        &config,
        &sealer.cargo(),
        &policy.cargo(),
    )
}

fn assert_disallowed_license_and_missing_stub(
    workspace: &Path,
    reduced: &Path,
    config: &Path,
    sealer_cargo: &Path,
    policy_cargo: &Path,
) -> TestResult {
    let apache = workspace.join("deny-apache.toml");
    write(
        &apache,
        b"[bans]\nwildcards = \"allow\"\n\n[licenses]\nallow = [\"Apache-2.0\"]\n",
    )?;
    let mut full_failed = Vec::new();
    deny_check(
        workspace,
        &apache,
        sealer_cargo,
        &[],
        &mut full_failed,
        "full-apache",
    )?;
    let mut reduced_failed = Vec::new();
    deny_check(
        reduced,
        &apache,
        policy_cargo,
        &[
            "--metadata-path",
            reduced.join("metadata.json").to_str().unwrap_or_default(),
        ],
        &mut reduced_failed,
        "reduced-apache",
    )?;
    assert!(!full_failed[0].1 && !reduced_failed[0].1);
    let stub_path = reduced.join("crates/libdep/src/lib.rs");
    fs::remove_file(&stub_path)?;
    let broken = deny_check(
        reduced,
        config,
        policy_cargo,
        &[],
        &mut Vec::new(),
        "broken",
    )?;
    assert!(!broken.status.success(), "the stub was not required");
    assert!(stderr(&broken).contains("no targets specified in the manifest"));
    Ok(())
}
