// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::artifact_support::error_lines;
use crate::exec_support::{Ran, Scratch};

pub(crate) const SENTINEL: &[u8] = b"outside-sentinel";

pub(crate) struct Layout {
    pub(crate) workspace: PathBuf,
    pub(crate) temp: PathBuf,
    pub(crate) tool: PathBuf,
    pub(crate) home: PathBuf,
    pub(crate) outside: PathBuf,
}

impl Layout {
    pub(crate) fn of(scratch: &Scratch) -> Result<Self> {
        let workspace = scratch.workspace();
        let root = workspace.parent().context("workspace parent")?.to_owned();
        let layout = Self {
            workspace,
            temp: scratch.temp(),
            tool: root.join("_tool"),
            home: root.join("home"),
            outside: root.join("outside"),
        };
        for dir in [
            &layout.workspace,
            &layout.temp,
            &layout.tool,
            &layout.home,
            &layout.outside,
        ] {
            fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        fs::write(layout.outside.join("marker.txt"), SENTINEL)?;
        for root in [&layout.workspace, &layout.temp, &layout.tool, &layout.home] {
            assert!(
                !layout.outside.starts_with(root) && !root.starts_with(&layout.outside),
                "{} overlaps the root {}",
                layout.outside.display(),
                root.display()
            );
        }
        Ok(layout)
    }

    pub(crate) fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    pub(crate) fn process(&self) -> Vec<(String, String)> {
        vec![
            ("HOME".to_owned(), Self::text(&self.home)),
            ("RUNNER_TOOL_CACHE".to_owned(), Self::text(&self.tool)),
        ]
    }

    pub(crate) fn outside_listing(&self) -> Result<Vec<(String, Vec<u8>)>> {
        let mut found = Vec::new();
        listing(&self.outside, &self.outside, &mut found)?;
        found.sort();
        Ok(found)
    }

    pub(crate) fn untouched() -> Vec<(String, Vec<u8>)> {
        vec![("marker.txt".to_owned(), SENTINEL.to_vec())]
    }

    pub(crate) fn link_out(&self, name: &str) -> Result<PathBuf> {
        let link = self.workspace.join(name);
        std::os::unix::fs::symlink(&self.outside, &link)?;
        Ok(link)
    }

    pub(crate) fn refusal_problems(
        &self,
        ran: &Ran,
        variant: &str,
        declared: &str,
    ) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        if ran.code != Some(1) {
            problems.push(format!("{variant}: exit {:?}", ran.code));
        }
        let workspace = Self::text(&self.workspace);
        if !error_lines(&ran.stdout)
            .iter()
            .any(|line| line.contains(declared) && line.contains(&workspace))
        {
            problems.push(format!(
                "{variant}: no error naming {declared} and {workspace}"
            ));
        }
        let listing = self.outside_listing()?;
        if listing != Self::untouched() {
            problems.push(format!("{variant}: outside changed to {listing:?}"));
        }
        if !problems.is_empty() {
            problems.push(format!("{variant} output:\n{}", ran.stdout));
        }
        Ok(problems)
    }

    pub(crate) fn assert_refused(&self, ran: &Ran, variant: &str, declared: &str) -> Result<()> {
        let problems = self.refusal_problems(ran, variant, declared)?;
        assert!(problems.is_empty(), "{}", problems.join("\n"));
        Ok(())
    }

    pub(crate) fn expanded(&self, text: &str) -> String {
        let workspace = self
            .workspace
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        text.replace("{outside}", &Self::text(&self.outside))
            .replace("{workspace}", &workspace)
    }

    pub(crate) fn absent_problems(&self, variant: &str, absent: &str) -> Vec<String> {
        let path = self.workspace.join(absent);
        if fs::symlink_metadata(&path).is_ok() {
            vec![format!("{variant}: {} exists", path.display())]
        } else {
            Vec::new()
        }
    }

    pub(crate) fn reason_problems(
        &self,
        ran: &Ran,
        variant: &str,
        reason: &str,
    ) -> Result<Vec<String>> {
        if error_lines(&ran.stdout)
            .iter()
            .any(|line| line.contains(reason))
        {
            return Ok(Vec::new());
        }
        Ok(vec![
            format!("{variant}: no error line names {reason}"),
            format!("{variant} output:\n{}", ran.stdout),
        ])
    }
}

fn listing(base: &Path, dir: &Path, found: &mut Vec<(String, Vec<u8>)>) -> Result<()> {
    for item in fs::read_dir(dir)? {
        let path = item?.path();
        let name = path.strip_prefix(base)?.to_string_lossy().into_owned();
        let meta = fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            found.push((format!("{name}/"), Vec::new()));
            listing(base, &path, found)?;
        } else if meta.is_file() {
            found.push((name, fs::read(&path)?));
        } else {
            found.push((format!("{name}@"), Vec::new()));
        }
    }
    Ok(())
}
