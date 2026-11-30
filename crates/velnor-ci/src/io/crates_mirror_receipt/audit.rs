// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::{LIMIT, Observation, authorize_path, finish_path, strip};
use crate::io::managed_provenance;
use crate::provenance::MirrorIdentity;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(in crate::io) enum Pass {
    One,
    Two,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    schema: u8,
    fingerprint: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Done {
    pid: u32,
    passes: Pass,
}

pub(in crate::io) struct AuditGroup {
    path: PathBuf,
    device: u64,
    inode: u64,
    request: Vec<u8>,
    slots: Vec<(u64, u64)>,
}

pub(in crate::io) struct AuditChild {
    path: PathBuf,
    request: Vec<u8>,
    cwd: PathBuf,
    argv: Vec<String>,
    identity: MirrorIdentity,
}

fn fingerprint(cwd: &Path, argv: &[String], identity: &MirrorIdentity) -> Option<String> {
    if argv.len() > 256 || argv.iter().map(String::len).sum::<usize>() > 16384 {
        return None;
    }
    let bytes = serde_json::to_vec(&(cwd, argv, identity)).ok()?;
    (bytes.len() as u64 <= LIMIT).then(|| velnor_rust::sha256_hex(&bytes))
}

fn write_new(path: &Path, bytes: &[u8]) -> Option<()> {
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .ok()?
        .write_all(bytes)
        .ok()
}

fn read(path: &Path) -> Option<Vec<u8>> {
    if !std::fs::symlink_metadata(path).ok()?.file_type().is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= LIMIT).then_some(bytes)
}

fn entries(path: &Path, expected: &[&str]) -> Option<()> {
    let found = std::fs::read_dir(path)
        .ok()?
        .map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect::<Option<BTreeSet<_>>>()?;
    (found == expected.iter().map(|s| (*s).to_owned()).collect()).then_some(())
}

fn directory(path: &Path) -> Option<()> {
    std::fs::symlink_metadata(path)
        .ok()?
        .file_type()
        .is_dir()
        .then_some(())
}

impl AuditGroup {
    pub(in crate::io) fn start(
        runner_temp: &Path,
        cwd: &Path,
        compiler_argv: &[String],
        identity: &MirrorIdentity,
    ) -> Option<Self> {
        let parent = std::fs::canonicalize(runner_temp).ok()?;
        let cwd = std::fs::canonicalize(cwd).ok()?;
        let request = serde_json::to_vec(&Request {
            schema: 1,
            fingerprint: fingerprint(&cwd, compiler_argv, identity)?,
        })
        .ok()?;
        let path = parent.join(format!(".velnor-audit-receipt-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&path).ok()?;
        let metadata = std::fs::symlink_metadata(&path).ok()?;
        let mut group = Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
            request,
            slots: Vec::new(),
        };
        for name in ["pass-1", "pass-2"] {
            let slot = group.path.join(name);
            std::fs::DirBuilder::new().mode(0o700).create(&slot).ok()?;
            let metadata = std::fs::symlink_metadata(slot).ok()?;
            group.slots.push((metadata.dev(), metadata.ino()));
        }
        write_new(&group.path.join("request"), &group.request)?;
        Some(group)
    }

    pub(in crate::io) fn finish(self, child_pid: u32) -> Option<Vec<Observation>> {
        self.intact()?;
        entries(
            &self.path,
            &["request", "claim", "done", "pass-1", "pass-2"],
        )?;
        if read(&self.path.join("request"))? != self.request {
            return None;
        }
        let claim: u32 = serde_json::from_slice(&read(&self.path.join("claim"))?).ok()?;
        let done: Done = serde_json::from_slice(&read(&self.path.join("done"))?).ok()?;
        if claim != child_pid || done.pid != child_pid {
            return None;
        }
        let first = self.path.join("pass-1");
        let second = self.path.join("pass-2");
        for (path, expected) in [(&first, self.slots[0]), (&second, self.slots[1])] {
            let metadata = std::fs::symlink_metadata(path).ok()?;
            if !metadata.file_type().is_dir() || (metadata.dev(), metadata.ino()) != expected {
                return None;
            }
        }
        let mut observations = vec![finish_path(&first)?];
        match done.passes {
            Pass::One => entries(&second, &[])?,
            Pass::Two => observations.push(finish_path(&second)?),
        }
        Some(observations)
    }

    fn intact(&self) -> Option<()> {
        let metadata = std::fs::symlink_metadata(&self.path).ok()?;
        (metadata.file_type().is_dir()
            && metadata.dev() == self.device
            && metadata.ino() == self.inode)
            .then_some(())
    }
}

impl Drop for AuditGroup {
    fn drop(&mut self) {
        if self.intact().is_some() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

impl AuditChild {
    pub(in crate::io) fn attach(
        cwd: &Path,
        requested: &[String],
        resolved: &[String],
    ) -> Option<Self> {
        if requested != resolved {
            return None;
        }
        let cwd = std::fs::canonicalize(cwd).ok()?;
        if std::fs::canonicalize(std::env::current_dir().ok()?).ok()? != cwd {
            return None;
        }
        let identity = managed_provenance::resolve()??;
        let temp = std::env::var_os("RUNNER_TEMP").filter(|v| !v.is_empty())?;
        let parent = std::fs::canonicalize(temp).ok()?;
        let path = parent.join(format!(".velnor-audit-receipt-{}", nix::unistd::getppid()));
        directory(&path)?;
        if path.join("claim").exists() {
            let _ = write_new(&path.join("duplicate"), b"");
            return None;
        }
        entries(&path, &["request", "pass-1", "pass-2"])?;
        directory(&path.join("pass-1"))?;
        directory(&path.join("pass-2"))?;
        let request = read(&path.join("request"))?;
        let parsed: Request = serde_json::from_slice(&request).ok()?;
        if parsed.schema != 1 || parsed.fingerprint != fingerprint(&cwd, resolved, &identity)? {
            return None;
        }
        if write_new(
            &path.join("claim"),
            &serde_json::to_vec(&std::process::id()).ok()?,
        )
        .is_none()
        {
            let _ = write_new(&path.join("duplicate"), b"");
            return None;
        }
        Some(Self {
            path,
            request,
            cwd,
            argv: resolved.to_vec(),
            identity,
        })
    }

    pub(in crate::io) fn arm(&self, command: &mut Command, pass: Pass) {
        strip(command);
        authorize_path(
            command,
            &self.path.join(match pass {
                Pass::One => "pass-1",
                Pass::Two => "pass-2",
            }),
        );
    }

    pub(in crate::io) fn complete(self, passes: Pass) {
        let valid = std::fs::canonicalize(std::env::current_dir().unwrap_or_default())
            .ok()
            .as_ref()
            == Some(&self.cwd)
            && managed_provenance::resolve().as_ref() == Some(&Some(self.identity.clone()))
            && read(&self.path.join("request")).as_ref() == Some(&self.request)
            && serde_json::from_slice::<Request>(&self.request)
                .ok()
                .and_then(|r| {
                    fingerprint(&self.cwd, &self.argv, &self.identity)
                        .map(|f| r.schema == 1 && r.fingerprint == f)
                })
                == Some(true);
        if !valid {
            return;
        }
        let Some(bytes) = serde_json::to_vec(&Done {
            pid: std::process::id(),
            passes,
        })
        .ok() else {
            return;
        };
        let staged = self.path.join("staged");
        if write_new(&staged, &bytes).is_some() {
            if std::fs::hard_link(&staged, self.path.join("done")).is_ok() {
                let _ = std::fs::remove_file(staged);
            }
        }
    }
}
