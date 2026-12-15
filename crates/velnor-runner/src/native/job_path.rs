// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::exec::ExecError;

const REFUSAL: &str = "path resolves outside the job workspace:";
const MAX_HOPS: usize = 40;
const MAX_DEPTH: usize = 128;

pub(crate) struct Roots {
    list: Vec<PathBuf>,
}

pub(crate) fn refused(message: &str) -> bool {
    message.starts_with(REFUSAL)
}

pub(crate) fn cache_path(
    path: &str,
    workspace: &Path,
    temp: &Path,
    home: Option<&str>,
) -> Result<PathBuf, ExecError> {
    let expanded = expand_home(path, home)?;
    let roots = Roots::new(workspace, temp, home.map(Path::new))?;
    let lexical = roots.confine(workspace, &expanded)?;
    if roots.listed(&lexical) {
        return Ok(lexical);
    }
    let Some(parent) = lexical
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Err(outside(&lexical));
    };
    let landed = land(parent)?;
    if roots.covers(&landed) {
        Ok(lexical)
    } else {
        Err(outside(&landed))
    }
}

fn expand_home(path: &str, home: Option<&str>) -> Result<PathBuf, ExecError> {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = home
                .ok_or_else(|| ExecError::Invalid("cannot expand '~' without HOME".to_owned()))?;
            Ok(PathBuf::from(format!("{home}{rest}")))
        }
        _ => Ok(PathBuf::from(path)),
    }
}

impl Roots {
    pub(crate) fn new(
        workspace: &Path,
        temp: &Path,
        home: Option<&Path>,
    ) -> Result<Self, ExecError> {
        let mut list = Vec::new();
        push_root(&mut list, workspace, true)?;
        push_root(&mut list, temp, true)?;
        if let Some(home) = home {
            push_root(&mut list, home, false)?;
        }
        Ok(Self { list })
    }

    pub(crate) fn paths(&self) -> &[PathBuf] {
        &self.list
    }

    pub(crate) fn confine(&self, workspace: &Path, declared: &Path) -> Result<PathBuf, ExecError> {
        let lexical = normalize(&if declared.is_absolute() {
            declared.to_path_buf()
        } else {
            workspace.join(declared)
        });
        if lexical.is_absolute() && self.covers(&lexical) {
            Ok(lexical)
        } else {
            Err(outside(&lexical))
        }
    }

    pub(crate) fn confine_resolved(
        &self,
        workspace: &Path,
        declared: &Path,
    ) -> Result<PathBuf, ExecError> {
        let lexical = self.confine(workspace, declared)?;
        let landed = land(&lexical)?;
        if self.covers(&landed) {
            Ok(lexical)
        } else {
            Err(outside(&landed))
        }
    }

    fn covers(&self, path: &Path) -> bool {
        self.list.iter().any(|root| path.starts_with(root))
    }

    fn listed(&self, path: &Path) -> bool {
        self.list.iter().any(|root| root == path)
    }
}

fn push_root(list: &mut Vec<PathBuf>, root: &Path, required: bool) -> Result<(), ExecError> {
    let normal = normalize(root);
    if !normal.is_absolute() {
        return if required {
            Err(ExecError::Invalid(format!(
                "job root is not absolute: {}",
                root.display()
            )))
        } else {
            Ok(())
        };
    }
    if normal == Path::new("/") {
        return if required {
            Err(outside(&normal))
        } else {
            Ok(())
        };
    }
    match fs::symlink_metadata(root) {
        Ok(meta) if meta.file_type().is_symlink() => Err(outside(root)),
        Ok(_) => {
            let resolved = match fs::canonicalize(root) {
                Ok(real) => real,
                Err(_) => land(root)?,
            };
            install(list, normal, &resolved, required)
        }
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            install(list, normal, &land(root)?, required)
        }
        Err(source) => Err(ExecError::io(format!("inspect {}", root.display()), source)),
    }
}

fn install(
    list: &mut Vec<PathBuf>,
    normal: PathBuf,
    resolved: &Path,
    required: bool,
) -> Result<(), ExecError> {
    let resolved = normalize(resolved);
    if universal(&resolved) {
        return if required {
            Err(outside(Path::new("/")))
        } else {
            Ok(())
        };
    }
    if normal != resolved && same_directory(&normal, &resolved) {
        list.push(normal);
    }
    list.push(resolved);
    Ok(())
}

fn same_directory(lexical: &Path, resolved: &Path) -> bool {
    if resolved.starts_with(lexical) {
        return false;
    }
    directory_of(lexical, 0).is_some_and(|found| found == resolved)
}

fn directory_of(path: &Path, depth: usize) -> Option<PathBuf> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Ok(canonical) = fs::canonicalize(path) {
        return Some(canonical);
    }
    let parent = path.parent().filter(|parent| *parent != path)?;
    let name = path.file_name()?;
    Some(directory_of(parent, depth + 1)?.join(name))
}

fn universal(path: &Path) -> bool {
    normalize(path) == Path::new("/")
}

fn outside(path: &Path) -> ExecError {
    ExecError::Invalid(format!("{REFUSAL} {}", path.display()))
}

fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

fn land(path: &Path) -> Result<PathBuf, ExecError> {
    land_at(path, &mut 0, 0)
}

fn land_at(path: &Path, hops: &mut usize, depth: usize) -> Result<PathBuf, ExecError> {
    if *hops > MAX_HOPS || depth > MAX_DEPTH {
        return Err(outside(path));
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            *hops += 1;
            let target = fs::read_link(path)
                .map_err(|source| ExecError::io(format!("read {}", path.display()), source))?;
            let parent = path.parent().unwrap_or(Path::new("/"));
            let next = if target.is_absolute() {
                target
            } else {
                parent.join(target)
            };
            land_at(&next, hops, depth + 1)
        }
        Ok(_) => fs::canonicalize(path)
            .map_err(|source| ExecError::io(format!("resolve {}", path.display()), source)),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => {
            let Some(parent) = path.parent().filter(|parent| *parent != path) else {
                return Ok(path.to_path_buf());
            };
            let base = land_at(parent, hops, depth + 1)?;
            match path.components().next_back() {
                Some(Component::ParentDir) => {
                    let mut landed = base;
                    landed.pop();
                    Ok(landed)
                }
                Some(Component::Normal(name)) => Ok(base.join(name)),
                _ => Ok(base),
            }
        }
        Err(source) => Err(ExecError::io(format!("inspect {}", path.display()), source)),
    }
}
