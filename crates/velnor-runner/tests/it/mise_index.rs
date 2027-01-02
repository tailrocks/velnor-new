// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::{Context, Result};

use crate::mise_world::World;

pub(crate) const INDEX: &str = ".velnor-tools-index.bin";
pub(crate) const READY: &str = ".ready";

pub(crate) struct Entry {
    pub(crate) bin_dirs: Vec<String>,
    pub(crate) env_exports: Vec<(String, String)>,
    pub(crate) tool_versions: Vec<(String, String)>,
    pub(crate) mbx: Option<String>,
}

impl Entry {
    pub(crate) fn bin(bin_dir: &Path) -> Self {
        Self {
            bin_dirs: vec![bin_dir.to_string_lossy().into_owned()],
            env_exports: Vec::new(),
            tool_versions: Vec::new(),
            mbx: None,
        }
    }
}

pub(crate) fn encode(
    store_key: &str,
    activation_digest: &str,
    entry: &Entry,
) -> Result<(Vec<u8>, String)> {
    velnor_runner::broker_testing::tools_index_bytes(
        store_key,
        activation_digest,
        &entry.bin_dirs,
        &entry.env_exports,
        &entry.tool_versions,
        entry.mbx.as_deref(),
    )
}

pub(crate) fn write_keys(
    world: &World,
    entry: &Entry,
    store_key: &str,
    activation_digest: &str,
) -> Result<(std::path::PathBuf, String)> {
    world.unseal_store()?;
    world.mark_ready()?;
    let directory = world.index_dir();
    std::fs::create_dir_all(&directory).context("create the tools index directory")?;
    for name in [INDEX, READY] {
        let path = directory.join(name);
        if path.symlink_metadata().is_ok() {
            std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
        }
    }
    let (bytes, digest) = encode(store_key, activation_digest, entry)?;
    std::fs::write(directory.join(INDEX), bytes).context("write the tools index")?;
    std::fs::write(directory.join(READY), format!("{digest}\n"))
        .context("write the tools index marker")?;
    Ok((directory, digest))
}

pub(crate) fn write(world: &World, entry: &Entry) -> Result<(std::path::PathBuf, String)> {
    write_keys(world, entry, &world.tools_key(), &world.activation_digest())
}

pub(crate) fn tamper(path: &Path) -> Result<()> {
    let mut bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let at = bytes.len() / 2;
    bytes[at] ^= 0x01;
    std::fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}
