// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::mise_world::{World, job_fixture};

pub(crate) const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
pub(crate) const VERSION: &str = "1.2.3";
pub(crate) const SCRIPT: &[u8] = b"#!/bin/sh\necho velnor-ci-ran\n";

pub(crate) fn platform() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
        ("sha256-macos-arm64", "aarch64-apple-darwin")
    } else if cfg!(target_arch = "aarch64") {
        ("sha256-linux-arm64", "aarch64-unknown-linux-musl")
    } else {
        ("sha256-linux-x64", "x86_64-unknown-linux-musl")
    }
}

pub(crate) fn other_input() -> &'static str {
    match platform().0 {
        "sha256-macos-arm64" => "sha256-linux-arm64",
        "sha256-linux-arm64" => "sha256-linux-x64",
        _ => "sha256-macos-arm64",
    }
}

pub(crate) fn archive(entries: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut builder = tar::Builder::new(&mut encoder);
        for (name, body) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(u64::try_from(body.len())?);
            header.set_mode(0o755);
            header.set_cksum();
            builder.append_data(&mut header, *name, *body)?;
        }
        builder.finish()?;
    }
    Ok(encoder.finish()?)
}

pub(crate) fn archive_with_type(kind: tar::EntryType) -> Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    {
        let mut builder = tar::Builder::new(&mut encoder);
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(0);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, "velnor-ci", std::io::empty())?;
        builder.finish()?;
    }
    Ok(encoder.finish()?)
}

pub(crate) fn digest_of(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in Sha256::digest(bytes) {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn chmod(path: &Path, mode: u32) -> Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("chmod {}", path.display()))
}

pub(crate) fn populate_cas(world: &World, digest: &str) -> Result<PathBuf> {
    let tools = world.store.join("tools");
    let root = tools.join("velnor-ci");
    let dir = root.join(digest);
    std::fs::create_dir_all(&dir).context("create the tool store")?;
    let binary = dir.join("velnor-ci");
    std::fs::write(&binary, SCRIPT).context("write the cas binary")?;
    chmod(&binary, 0o555)?;
    std::fs::write(dir.join(".ready"), digest_of(SCRIPT)).context("write the ready marker")?;
    std::fs::write(dir.join("archive.sha256"), format!("{digest}\n"))
        .context("write the archive marker")?;
    chmod(&dir.join(".ready"), 0o444)?;
    chmod(&dir.join("archive.sha256"), 0o444)?;
    for directory in [&tools, &root, &dir] {
        chmod(directory, 0o755)?;
    }
    Ok(dir)
}

pub(crate) fn seed(world: &World, triple: &str, bytes: &[u8]) -> Result<PathBuf> {
    let root = world.root.join("seed");
    let directory = root.join("velnor-ci").join(VERSION);
    std::fs::create_dir_all(&directory).context("create the seed directory")?;
    std::fs::write(directory.join(format!("velnor-ci-{triple}.tar.gz")), bytes)
        .context("write the seed archive")?;
    Ok(root)
}

pub(crate) fn job(
    world: &World,
    repository: &str,
    git_ref: &str,
    version: Option<(&str, &str)>,
    input: &str,
    sha: &str,
) -> Result<PathBuf> {
    let mut message: Value =
        serde_json::from_slice(&std::fs::read(job_fixture("setup_velnor_real_action"))?)?;
    message["Steps"][0]["Reference"]["Ref"] = json!(git_ref);
    let mut pairs = vec![json!({
        "key": {"type": 0, "lit": input},
        "value": {"type": 0, "lit": sha}
    })];
    if let Some((name, value)) = version {
        pairs.push(json!({
            "key": {"type": 0, "lit": name},
            "value": {"type": 0, "lit": value}
        }));
    }
    message["Steps"][0]["Inputs"] = json!({"type": 2, "map": pairs});
    let github = message["ContextData"]["github"]["d"]
        .as_array_mut()
        .context("the github context")?;
    for entry in github.iter_mut() {
        if entry["k"] == "repository" {
            entry["v"]["s"] = json!(repository);
        }
        if entry["k"] == "repository_id" {
            entry["v"]["s"] = json!("4242");
        }
    }
    let path = world.root.join("setup-job.json");
    std::fs::write(&path, serde_json::to_vec(&message)?).context("write the job")?;
    Ok(path)
}

pub(crate) fn with_script(world: &World, job: &Path, script: &str) -> Result<PathBuf> {
    let mut message: Value = serde_json::from_slice(&std::fs::read(job)?)?;
    let step = json!({
        "Type": "action",
        "Id": "00000000-0000-0000-0000-0000000000f2",
        "Name": "__run",
        "ContextName": "__run",
        "Reference": {"Type": "script"},
        "DisplayNameToken": {"type": 0, "lit": "Use velnor-ci"},
        "Inputs": {"type": 2, "map": [
            {"key": {"type": 0, "lit": "script"}, "value": {"type": 0, "lit": script}}
        ]}
    });
    message["Steps"]
        .as_array_mut()
        .context("the job steps")?
        .push(step);
    let path = world.root.join("setup-script.json");
    std::fs::write(&path, serde_json::to_vec(&message)?).context("write the job")?;
    Ok(path)
}

pub(crate) fn refused(world: &World, job: &Path, expected: &str) -> Result<()> {
    let marker = world.temp().join("earlier-step-ran");
    let leading = world.with_leading_script(job, &format!("touch {}", marker.display()))?;
    let ran = world.run(&leading, &[])?;
    ensure!(
        ran.has_line(expected) && ran.has_line("job failed") && ran.code == Some(1),
        "{expected}\n{}",
        ran.stdout
    );
    ensure!(!marker.exists(), "an earlier step ran\n{}", ran.stdout);
    ensure!(!ran.stdout.contains("step 1"), "{}", ran.stdout);
    Ok(())
}
