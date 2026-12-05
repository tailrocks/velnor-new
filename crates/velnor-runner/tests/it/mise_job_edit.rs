// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::mise_world::{DEFAULT_SERVER, World, git};

impl World {
    pub(crate) fn with_text(&self, job: &Path, replace: &[(&str, &str)]) -> Result<PathBuf> {
        let mut text = std::fs::read_to_string(job)
            .context("read the job fixture")?
            .replace(DEFAULT_SERVER, &self.server_url());
        for (from, to) in replace {
            ensure!(text.contains(from), "{from} is not in {}", job.display());
            text = text.replace(from, to);
        }
        let patched = self.root.join("patched.json");
        std::fs::write(&patched, text).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn without_input(&self, job: &Path, name: &str) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        let inputs = message["Steps"][0]["Inputs"]["map"]
            .as_array_mut()
            .context("the step inputs")?;
        let before = inputs.len();
        inputs.retain(|pair| pair["key"]["lit"] != name);
        ensure!(inputs.len() < before, "{name} is not an input of the step");
        let patched = self.root.join("without-input.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn with_input(&self, job: &Path, name: &str, value: &str) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        let inputs = message["Steps"][0]["Inputs"]["map"]
            .as_array_mut()
            .context("the step inputs")?;
        inputs.retain(|pair| pair["key"]["lit"] != name);
        inputs.push(json!({
            "key": {"type": 0, "lit": name},
            "value": {"type": 0, "lit": value}
        }));
        let patched = self.root.join("with-input.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn with_job_env(&self, job: &Path, env: &[(&str, &str)]) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        let pairs: Vec<Value> = env
            .iter()
            .map(|(name, value)| {
                json!({
                    "key": {"type": 0, "lit": name},
                    "value": {"type": 0, "lit": value}
                })
            })
            .collect();
        message["EnvironmentVariables"] = json!([{"type": 2, "map": pairs}]);
        let patched = self.root.join("with-env.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn only_first_step(&self, job: &Path) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        message["Steps"]
            .as_array_mut()
            .context("the job steps")?
            .truncate(1);
        let patched = self.root.join("first-step.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn with_final_script(&self, job: &Path, script: &str) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        let inputs = message["Steps"][1]["Inputs"]["map"]
            .as_array_mut()
            .context("the script inputs")?;
        inputs[0]["value"]["lit"] = script.into();
        let patched = self.root.join("with-script.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn with_final_condition(&self, job: &Path, condition: &str) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        message["Steps"][1]["Condition"] = condition.into();
        let patched = self.root.join("with-condition.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn with_leading_script(&self, job: &Path, script: &str) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        let step = json!({
            "Type": "action",
            "Id": "00000000-0000-0000-0000-0000000000f1",
            "Name": "__run",
            "ContextName": "__run",
            "Reference": {"Type": "script"},
            "DisplayNameToken": {"type": 0, "lit": "Plant a fake git"},
            "Inputs": {"type": 2, "map": [
                {"key": {"type": 0, "lit": "script"}, "value": {"type": 0, "lit": script}}
            ]}
        });
        message["Steps"]
            .as_array_mut()
            .context("the job steps")?
            .insert(0, step);
        let patched = self.root.join("leading.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn with_trailing_scripts(&self, job: &Path, scripts: &[Value]) -> Result<PathBuf> {
        let mut message: Value =
            serde_json::from_slice(&std::fs::read(job).context("read the job fixture")?)
                .context("parse the job fixture")?;
        let steps = message["Steps"].as_array_mut().context("the job steps")?;
        for (index, script) in scripts.iter().enumerate() {
            steps.push(json!({
                "Type": "action",
                "Id": format!("00000000-0000-0000-0000-0000000001{index:02}"),
                "Name": format!("__run_{index}"),
                "ContextName": format!("__run_{index}"),
                "Reference": {"Type": "script"},
                "DisplayNameToken": {"type": 0, "lit": "Probe"},
                "Inputs": {"type": 2, "map": [
                    {"key": {"type": 0, "lit": "script"}, "value": script}
                ]}
            }));
        }
        let patched = self.root.join("trailing.json");
        std::fs::write(&patched, serde_json::to_vec(&message)?).context("write the job")?;
        Ok(patched)
    }

    pub(crate) fn commit_rust_toolchain(&self, bytes: &[u8]) -> Result<()> {
        let workspace = self.workspace();
        std::fs::write(workspace.join("rust-toolchain.toml"), bytes)
            .context("write rust-toolchain.toml")?;
        git(&workspace, &["add", "rust-toolchain.toml"])?;
        git(&workspace, &["commit", "--quiet", "--message", "toolchain"])?;
        self.committed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .toolchain = Some(bytes.to_vec());
        Ok(())
    }

    pub(crate) fn commit_rust_toolchain_symlink(&self) -> Result<()> {
        let workspace = self.workspace();
        std::os::unix::fs::symlink("mise.toml", workspace.join("rust-toolchain.toml"))
            .context("link rust-toolchain.toml")?;
        git(&workspace, &["add", "rust-toolchain.toml"])?;
        git(
            &workspace,
            &["commit", "--quiet", "--message", "toolchain link"],
        )
        .map(drop)
    }
}
