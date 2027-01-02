// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::error::CiError;

use super::fail;

pub(super) fn normalize_git(url: &str) -> String {
    let rest = url.strip_prefix("git+").unwrap_or(url);
    let rest = rest.split('#').next().unwrap_or(rest);
    let rest = rest.split('?').next().unwrap_or(rest);
    let rest = rest.trim_end_matches('/');
    rest.strip_suffix(".git").unwrap_or(rest).to_owned()
}

fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn relative(from: &Path, to: &Path) -> Result<String, CiError> {
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let common = from_parts
        .iter()
        .zip(&to_parts)
        .take_while(|(left, right)| left == right)
        .count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from_parts.len() {
        parts.push("..".to_owned());
    }
    for part in &to_parts[common..] {
        let Component::Normal(name) = part else {
            return Err(fail(format!("{} is not inside the closure", to.display())));
        };
        parts.push(name.to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        Ok(".".to_owned())
    } else {
        Ok(parts.join("/"))
    }
}

pub(super) struct Rewrite<'a> {
    packages: &'a BTreeMap<PathBuf, PathBuf>,
    git: &'a BTreeMap<String, PathBuf>,
    closure_root: &'a Path,
}

impl<'a> Rewrite<'a> {
    pub(super) fn new(
        packages: &'a BTreeMap<PathBuf, PathBuf>,
        git: &'a BTreeMap<String, PathBuf>,
        closure_root: &'a Path,
    ) -> Self {
        Self {
            packages,
            git,
            closure_root,
        }
    }

    fn resolve(&self, base: &Path, raw: &str) -> PathBuf {
        let path = Path::new(raw);
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        };
        let lexical = normalized(&joined);
        if self.packages.contains_key(&lexical) {
            return lexical;
        }
        std::fs::canonicalize(&joined).unwrap_or(lexical)
    }

    fn destination(&self, base: &Path, raw: &str) -> Result<PathBuf, CiError> {
        self.packages
            .get(&self.resolve(base, raw))
            .cloned()
            .ok_or_else(|| fail(format!("dependency path {raw} is outside the closure")))
    }

    fn rewrite_dependency(
        &self,
        dependency: &mut toml::Table,
        original_dir: &Path,
        dest_dir: &Path,
    ) -> Result<(), CiError> {
        if let Some(git) = dependency.get("git").and_then(toml::Value::as_str) {
            let dest = self
                .git
                .get(&normalize_git(git))
                .ok_or_else(|| fail("a git dependency is not in the closure"))?
                .clone();
            for key in ["git", "branch", "tag", "rev", "registry"] {
                dependency.remove(key);
            }
            let path = relative(dest_dir, &dest)?;
            dependency.insert("path".to_owned(), toml::Value::String(path));
            return Ok(());
        }
        if let Some(path) = dependency.get("path").and_then(toml::Value::as_str) {
            let dest = self.destination(original_dir, path)?;
            let relative_path = relative(dest_dir, &dest)?;
            dependency.insert("path".to_owned(), toml::Value::String(relative_path));
        }
        Ok(())
    }

    fn rewrite_dependencies(
        &self,
        dependencies: &mut toml::Table,
        original_dir: &Path,
        dest_dir: &Path,
    ) -> Result<(), CiError> {
        for (_, value) in dependencies.iter_mut() {
            if let Some(dependency) = value.as_table_mut() {
                self.rewrite_dependency(dependency, original_dir, dest_dir)?;
            }
        }
        Ok(())
    }

    fn rewrite_section(
        &self,
        table: &mut toml::Table,
        original_dir: &Path,
        dest_dir: &Path,
    ) -> Result<(), CiError> {
        for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(toml::Value::Table(dependencies)) = table.get_mut(key) {
                self.rewrite_dependencies(dependencies, original_dir, dest_dir)?;
            }
        }
        if let Some(toml::Value::Table(targets)) = table.get_mut("target") {
            for (_, value) in targets.iter_mut() {
                if let Some(target) = value.as_table_mut() {
                    self.rewrite_section(target, original_dir, dest_dir)?;
                }
            }
        }
        Ok(())
    }

    fn rewrite_workspace(
        &self,
        workspace: &mut toml::Table,
        original_dir: &Path,
        dest_dir: &Path,
    ) -> Result<(), CiError> {
        if let Some(toml::Value::Table(dependencies)) = workspace.get_mut("dependencies") {
            self.rewrite_dependencies(dependencies, original_dir, dest_dir)?;
        }
        workspace.remove("exclude");
        workspace.remove("default-members");
        if let Some(toml::Value::Array(members)) = workspace.get_mut("members") {
            let mut rewritten = Vec::new();
            for member in members.iter() {
                let Some(text) = member.as_str() else {
                    return Err(fail("a workspace member is not a path"));
                };
                if text.contains(['*', '?', '[']) {
                    rewritten.push(member.clone());
                    continue;
                }
                let dest = self.destination(original_dir, text)?;
                rewritten.push(toml::Value::String(relative(self.closure_root, &dest)?));
            }
            *members = rewritten;
        }
        Ok(())
    }

    pub(super) fn manifest(&self, original: &Path, dest_dir: &Path) -> Result<String, CiError> {
        let text = std::fs::read_to_string(original)
            .map_err(|e| fail(format!("read {}: {e}", original.display())))?;
        let mut table: toml::Table = toml::from_str(&text)
            .map_err(|e| fail(format!("parse {}: {e}", original.display())))?;
        let original_dir = original.parent().unwrap_or(Path::new("/"));
        if let Some(toml::Value::Table(package)) = table.get_mut("package") {
            let name = package
                .get("name")
                .and_then(toml::Value::as_str)
                .unwrap_or("package")
                .to_owned();
            for key in ["repository", "homepage", "documentation"] {
                if package.contains_key(key) {
                    package.insert(
                        key.to_owned(),
                        toml::Value::String(format!("https://redacted.invalid/{name}")),
                    );
                }
            }
            if package
                .get("readme")
                .and_then(toml::Value::as_str)
                .is_some_and(|readme| {
                    let path = Path::new(readme);
                    path.is_absolute()
                        || path
                            .components()
                            .any(|part| matches!(part, Component::ParentDir))
                })
            {
                package.remove("readme");
            }
        }
        self.rewrite_section(&mut table, original_dir, dest_dir)?;
        if let Some(toml::Value::Table(workspace)) = table.get_mut("workspace") {
            self.rewrite_workspace(workspace, original_dir, dest_dir)?;
        }
        if let Some(toml::Value::Table(patches)) = table.get_mut("patch") {
            let mut sanitized = toml::Table::new();
            for (source, value) in patches.iter() {
                if source == "crates-io" || source.starts_with("registry") {
                    let mut table = value.clone();
                    if let Some(dependencies) = table.as_table_mut() {
                        self.rewrite_dependencies(dependencies, original_dir, dest_dir)?;
                    }
                    sanitized.insert(source.clone(), table);
                }
            }
            *patches = sanitized;
        }
        toml::to_string(&table).map_err(|e| fail(format!("serialize {}: {e}", original.display())))
    }

    pub(super) fn lockfile(text: &str) -> Result<String, CiError> {
        let mut table: toml::Table =
            toml::from_str(text).map_err(|e| fail(format!("parse Cargo.lock: {e}")))?;
        if let Some(toml::Value::Array(packages)) = table.get_mut("package") {
            for package in packages.iter_mut() {
                let Some(entry) = package.as_table_mut() else {
                    continue;
                };
                if entry
                    .get("source")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|source| source.starts_with("git+"))
                {
                    entry.remove("source");
                    entry.remove("checksum");
                }
            }
        }
        toml::to_string(&table).map_err(|e| fail(format!("serialize Cargo.lock: {e}")))
    }
}
