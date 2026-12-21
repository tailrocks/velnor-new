// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::exec::ExecError;

const HOPS: usize = 40;

#[derive(Clone)]
struct Cursor {
    root: usize,
    parts: Vec<OsString>,
}

#[derive(Clone)]
enum Reached {
    Directory(Cursor),
    Missing,
    Other,
}

struct Resolver<'a> {
    roots: &'a [PathBuf],
    canonical: &'a [PathBuf],
    link: &'a Path,
    hops: usize,
    resolved: &'a mut HashMap<PathBuf, Reached>,
}

fn read_failed(path: &Path) -> impl FnOnce(std::io::Error) -> ExecError + '_ {
    move |source| ExecError::io(format!("read {}", path.display()), source)
}

fn escapes(link: &Path) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} leads out of the job's tools store; refusing to install through it",
        link.display()
    ))
}

impl Resolver<'_> {
    fn path(&self, cursor: &Cursor) -> PathBuf {
        let mut path = self.roots[cursor.root].clone();
        path.extend(&cursor.parts);
        path
    }

    fn rooted<'t>(&self, target: &'t Path) -> Option<(usize, &'t Path)> {
        self.roots
            .iter()
            .enumerate()
            .chain(self.canonical.iter().enumerate())
            .find_map(|(index, root)| target.strip_prefix(root).ok().map(|rest| (index, rest)))
    }

    fn missing(&self, rest: &[Component<'_>]) -> Result<Reached, ExecError> {
        if rest.contains(&Component::ParentDir) {
            Err(escapes(self.link))
        } else {
            Ok(Reached::Missing)
        }
    }

    fn follow(&mut self, from: Cursor, target: &Path) -> Result<Reached, ExecError> {
        self.hops += 1;
        if self.hops > HOPS {
            return Err(escapes(self.link));
        }
        let (mut cursor, rest) = if target.is_absolute() {
            let (root, rest) = self.rooted(target).ok_or_else(|| escapes(self.link))?;
            (
                Cursor {
                    root,
                    parts: Vec::new(),
                },
                rest,
            )
        } else {
            (from, target)
        };
        let parts: Vec<Component<'_>> = rest.components().collect();
        for (index, component) in parts.iter().enumerate() {
            let name = match component {
                Component::CurDir => continue,
                Component::ParentDir => {
                    cursor.parts.pop().ok_or_else(|| escapes(self.link))?;
                    continue;
                }
                Component::Normal(name) => name,
                Component::RootDir | Component::Prefix(_) => return Err(escapes(self.link)),
            };
            let next = self.path(&cursor).join(name);
            let kind = match std::fs::symlink_metadata(&next) {
                Ok(metadata) => metadata.file_type(),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    return self.missing(&parts[index + 1..]);
                }
                Err(error) => return Err(read_failed(&next)(error)),
            };
            if kind.is_dir() {
                cursor.parts.push(name.to_os_string());
            } else if kind.is_symlink() {
                match self.through(cursor, next)? {
                    Reached::Directory(found) => cursor = found,
                    Reached::Missing => return self.missing(&parts[index + 1..]),
                    Reached::Other => return Ok(Reached::Other),
                }
            } else {
                return Ok(Reached::Other);
            }
        }
        Ok(Reached::Directory(cursor))
    }

    fn through(&mut self, from: Cursor, link: PathBuf) -> Result<Reached, ExecError> {
        if let Some(reached) = self.resolved.get(&link) {
            return Ok(reached.clone());
        }
        let text = std::fs::read_link(&link).map_err(read_failed(&link))?;
        let reached = self.follow(from, &text)?;
        self.resolved.insert(link, reached.clone());
        Ok(reached)
    }
}

pub(super) fn refuse_escapes(roots: &[PathBuf], canonical: &[PathBuf]) -> Result<(), ExecError> {
    let mut known = HashMap::new();
    for (root, base) in roots.iter().enumerate() {
        let mut pending = vec![Vec::<OsString>::new()];
        while let Some(parts) = pending.pop() {
            let mut directory = base.clone();
            directory.extend(&parts);
            let entries = std::fs::read_dir(&directory).map_err(read_failed(&directory))?;
            for entry in entries {
                let entry = entry.map_err(read_failed(&directory))?;
                let kind = entry.file_type().map_err(read_failed(&entry.path()))?;
                if kind.is_dir() {
                    let mut child = parts.clone();
                    child.push(entry.file_name());
                    pending.push(child);
                } else if kind.is_symlink() {
                    let link = entry.path();
                    let mut resolver = Resolver {
                        roots,
                        canonical,
                        link: &link,
                        hops: 0,
                        resolved: &mut known,
                    };
                    let from = Cursor {
                        root,
                        parts: parts.clone(),
                    };
                    resolver.through(from, link.clone())?;
                }
            }
        }
    }
    Ok(())
}
