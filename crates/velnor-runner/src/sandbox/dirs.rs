// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::DirBuilder;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt, chown};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use super::args::{SandboxArgs, normalized};
use super::flatten::Wedged;
use super::layout::{cgroup_of, root_of, stage_dir_of, work_dir_of};
use super::mountinfo::Mounts;
use super::{GEN_ROOT, Layout, RootLink, STORE_ROOT, flatten, net};

const STORE_SCOPES: [&str; 2] = ["cache", "git"];
const LINK_NAMES: [&str; 6] = ["bin", "sbin", "lib", "lib32", "lib64", "libx32"];
const PRIVATE: u32 = 0o700;
const STICKY: u32 = 0o1777;
const WRITABLE_BY_OTHERS: u32 = 0o022;

fn root_links() -> Vec<RootLink> {
    LINK_NAMES
        .iter()
        .filter_map(|name| {
            let target = std::fs::read_link(Path::new("/").join(name)).ok()?;
            Some(RootLink {
                name: (*name).to_owned(),
                target,
            })
        })
        .collect()
}

fn real_directory(path: &Path) -> Result<()> {
    let metadata =
        std::fs::symlink_metadata(path).with_context(|| format!("inspect {}", path.display()))?;
    ensure!(
        metadata.is_dir() && metadata.uid() == 0,
        "{} is not a root-owned directory",
        path.display()
    );
    Ok(())
}

pub(super) fn provisioned(path: &Path) -> Result<()> {
    real_directory(path).with_context(|| {
        format!(
            "{} is missing or unsafe; provision the machine before starting a job",
            path.display()
        )
    })?;
    ensure!(
        std::fs::symlink_metadata(path)?.mode() & WRITABLE_BY_OTHERS == 0,
        "{} is writable by group or others",
        path.display()
    );
    Ok(())
}

fn is_owner_hash(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|text| {
        text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn is_seed_scope(path: &Path) -> bool {
    path.strip_prefix(Path::new(STORE_ROOT).join("git-seeds"))
        .ok()
        .and_then(|rest| rest.components().next())
        .is_some_and(|part| match part {
            std::path::Component::Normal(name) => is_owner_hash(name),
            _ => false,
        })
}

pub(super) fn is_store_scope(path: &Path) -> bool {
    normalized(path)
        && (is_seed_scope(path)
            || STORE_SCOPES.iter().any(|scope| {
                path.strip_prefix(Path::new(STORE_ROOT).join(scope))
                    .is_ok_and(|rest| rest.components().next().is_some())
            }))
}

pub(super) fn layout(args: &SandboxArgs, read_only: Vec<PathBuf>) -> Result<Layout> {
    for path in &read_only {
        ensure!(
            is_store_scope(path),
            "{} is not a directory under the cache or git store",
            path.display()
        );
        real_directory(path)?;
    }
    Ok(Layout {
        root: root_of(args.reservation),
        cgroup: cgroup_of(args.reservation),
        netns: net::netns_path(args.reservation),
        uid: args.uid,
        gid: args.gid,
        home: args.home.clone(),
        work_dir: work_dir_of(args.reservation),
        stage_dir: stage_dir_of(args.reservation),
        store_read_only: read_only,
        root_links: root_links(),
    })
}

fn create(path: &Path, mode: u32, owner: Option<(u32, u32)>) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(mode)
        .create(path)
        .with_context(|| format!("create {}", path.display()))?;
    if let Some((uid, gid)) = owner {
        chown(path, Some(uid), Some(gid))
            .with_context(|| format!("hand {} to the job user", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .with_context(|| format!("set the mode of {}", path.display()))?;
    }
    Ok(())
}

pub(super) fn remove(path: &Path, mounts: &Mounts) -> Result<()> {
    if mounts.at_or_below(path) {
        return Err(Wedged::Mounted(path.display().to_string()).into());
    }
    flatten::empty(path)?;
    match std::fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("remove {}", path.display())),
    }
}

pub(super) fn prepare(layout: &Layout) -> Result<()> {
    let generations = Path::new(GEN_ROOT);
    for directory in [generations.join("work"), generations.join("stage")] {
        provisioned(&directory)?;
    }
    let mounts = Mounts::read()?;
    for stale in [&layout.work_dir, &layout.stage_dir, &layout.root] {
        remove(stale, &mounts)?;
    }
    if let Some(parent) = layout.root.parent() {
        create(parent, PRIVATE, None)?;
    }
    let owner = Some((layout.uid, layout.gid));
    create(&layout.root, PRIVATE, None)?;
    create(&layout.work_dir, PRIVATE, owner)?;
    create(&layout.work_dir.join("home"), PRIVATE, owner)?;
    create(&layout.work_dir.join("tmp"), STICKY, owner)?;
    create(&layout.stage_dir, PRIVATE, owner)
}
