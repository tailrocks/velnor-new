// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::mise_world::World;

pub(crate) const PINNED_MBX: &str = "#!/bin/sh\n[ -n \"$MBX_CARGO_SHIM_PATH\" ] || exit 64\necho \"PINNED-MBX shim=$MBX_CARGO_SHIM_MODE args=$*\"\n";
pub(crate) const MBX_TOOL: &str =
    "mr-boxington = { version = \"v1.31.0\", workflow = \"release.yml@refs/heads/main\" }\n";
pub(crate) const MBX_LOCK: &str = "[[tools.mr-boxington]]\nversion = \"1.31.0\"\nbackend = \"packslip:github.com/jdx/mr-boxington\"\n";
pub(crate) const MBX_WRAPPER: &str =
    "\n[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n";

pub(crate) fn routed_config() -> String {
    format!(
        "[settings]\nlockfile = true\n\n[tools]\nrust = {{ version = \"1.90.0\", mr_boxington = true }}\n{MBX_TOOL}"
    )
}

pub(crate) fn routed_lock() -> String {
    format!("[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n\n{MBX_LOCK}")
}

pub(crate) fn without_routing(input: &str) -> Result<toml::Table> {
    let mut config: toml::Table = input.parse().context("parse the input")?;
    config.remove("wrappers");
    if let Some(tools) = config.get_mut("tools").and_then(toml::Value::as_table_mut) {
        for tool in ["rust", "core:rust"] {
            match tools.get_mut(tool) {
                Some(toml::Value::Table(options)) => drop(options.remove("mr_boxington")),
                Some(toml::Value::Array(entries)) => {
                    for entry in entries.iter_mut().filter_map(toml::Value::as_table_mut) {
                        entry.remove("mr_boxington");
                    }
                }
                _ => {}
            }
        }
    }
    Ok(config)
}

pub(crate) fn key_order(text: &str, table: &str) -> Result<Vec<String>> {
    let document = toml::de::DeTable::parse(text).context("parse the received config")?;
    let mut keys: Vec<_> = document
        .get_ref()
        .get(table)
        .and_then(|section| section.get_ref().as_table())
        .context("the table")?
        .keys()
        .collect();
    keys.sort_by_key(|key| key.span().start);
    Ok(keys.iter().map(|key| key.get_ref().to_string()).collect())
}

pub(crate) fn plant_executable(path: &Path, content: &str) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("the executable parent")?)
        .context("create the executable directory")?;
    std::fs::write(path, content).context("write the executable")?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .context("make the executable runnable")
}

fn seal_files_under(directory: &Path) -> Result<()> {
    for entry in std::fs::read_dir(directory).context("list the directory")? {
        let path = entry?.path();
        let meta = std::fs::symlink_metadata(&path).context("stat the entry")?;
        if meta.is_dir() {
            seal_files_under(&path)?;
        } else if meta.is_file() {
            let mode = meta.permissions().mode() & !0o222;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
                .context("seal the file")?;
        }
    }
    Ok(())
}

impl World {
    pub(crate) fn mbx_root(&self, version: &str) -> PathBuf {
        self.data_dir().join("installs/mr-boxington").join(version)
    }

    pub(crate) fn pinned_mbx_root(&self) -> PathBuf {
        self.mbx_root("1.31.0")
    }

    pub(crate) fn pinned_mbx(&self) -> PathBuf {
        self.pinned_mbx_root().join(".mise-bins/mbx")
    }

    pub(crate) fn plant_pinned_mbx(&self) -> Result<PathBuf> {
        self.plant_mbx("1.31.0")
    }

    pub(crate) fn plant_mbx(&self, version: &str) -> Result<PathBuf> {
        self.unseal_store()?;
        let root = self.mbx_root(version);
        let real = root.join("mbx");
        plant_executable(&real, PINNED_MBX)?;
        let path = root.join(".mise-bins/mbx");
        std::fs::create_dir_all(path.parent().context("the mbx parent")?)
            .context("create the mise bins directory")?;
        let _ = std::fs::remove_file(&path);
        std::os::unix::fs::symlink(&real, &path).context("link the mise bin")?;
        Ok(path)
    }

    pub(crate) fn seal_read_only(&self) -> Result<()> {
        self.seal_store()?;
        for home in [self.data_dir(), self.rustup_dir(), self.cargo_dir()] {
            seal_files_under(&home)?;
        }
        let probe = self.data_dir().join("write-probe");
        if std::fs::File::create(&probe).is_ok() {
            let _ = std::fs::remove_file(&probe);
            bail!(
                "a 0555 directory is writable by this process (running as root?); the sealed store cannot be tested here"
            );
        }
        Ok(())
    }

    pub(crate) fn with_second_mise(&self, job: &Path) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job")?)
                .context("parse the job")?;
        let steps = message["Steps"].as_array_mut().context("the job steps")?;
        let mut second = steps[0].clone();
        second["Id"] = "00000000-0000-0000-0000-0000000000a2".into();
        second["Name"] = "mise_again".into();
        second["ContextName"] = "mise_again".into();
        steps.insert(1, second);
        let patched = self.root.join("two-mise.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }
}
