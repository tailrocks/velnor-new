// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod fsutil;
mod reflink;

use std::collections::VecDeque;
use std::ffi::CStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};

#[cfg(target_os = "macos")]
use rustix::fd::AsFd;
use rustix::fd::OwnedFd;
use rustix::fs::{
    AtFlags, Dir, FileType, Mode, Stat, Timestamps, fstat, mkdirat, readlinkat, statat, symlinkat,
};
use rustix::io::Errno;

use crate::error::CowError;
use fsutil::{
    copy_file, finalize_dirs, finalize_file, is_dot, join_rel, open_dir_at, open_dir_in, timestamps,
};
use reflink::ReflinkFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CowPolicy {
    Fallback,
    StrictReflink,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CloneReport {
    pub files_cloned: u64,
    pub files_copied: u64,
    pub bytes_cloned: u64,
    pub bytes_copied: u64,
    pub dirs: u64,
    pub symlinks: u64,
    pub sockets_skipped: u64,
}

#[derive(Debug)]
pub struct CowEngine;

impl CowEngine {
    pub fn clone_tree(
        src: &Path,
        dst: &Path,
        policy: CowPolicy,
        jobs: usize,
    ) -> Result<CloneReport, CowError> {
        let src_fd = open_dir_at(src).map_err(|error| CowError::io(src, error))?;
        let root_stat = fstat(&src_fd).map_err(|error| CowError::io(src, error))?;
        mkdirat(rustix::fs::CWD, dst, Mode::RWXU).map_err(|error| match error {
            Errno::EXIST => CowError::DestinationExists {
                path: dst.to_path_buf(),
            },
            other => CowError::io(dst, other),
        })?;
        let result = clone_into(src_fd, &root_stat, dst, policy, jobs);
        if result.is_err() {
            let _ = std::fs::remove_dir_all(dst);
        }
        result
    }
}

fn clone_into(
    src_fd: OwnedFd,
    root_stat: &Stat,
    dst: &Path,
    policy: CowPolicy,
    jobs: usize,
) -> Result<CloneReport, CowError> {
    let dst_fd = open_dir_at(dst).map_err(|error| CowError::io(dst, error))?;
    let state = Shared {
        queue: Mutex::new(Queue {
            tasks: VecDeque::from([Task {
                src: src_fd,
                dst: dst_fd,
                rel: PathBuf::new(),
            }]),
            pending: 1,
            error: None,
            dirs: Vec::new(),
        }),
        wake: Condvar::new(),
    };
    let totals = run_workers(&state, policy, jobs.max(1))?;
    let mut queue = state
        .queue
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(error) = queue.error {
        return Err(error);
    }
    finalize_dirs(dst, root_stat, &mut queue.dirs)?;
    let mut report = CloneReport::default();
    for total in totals {
        report.files_cloned += total.files_cloned;
        report.files_copied += total.files_copied;
        report.bytes_cloned += total.bytes_cloned;
        report.bytes_copied += total.bytes_copied;
        report.dirs += total.dirs;
        report.symlinks += total.symlinks;
        report.sockets_skipped += total.sockets_skipped;
    }
    Ok(report)
}

#[derive(Debug)]
struct Task {
    src: OwnedFd,
    dst: OwnedFd,
    rel: PathBuf,
}

#[derive(Debug)]
struct DirMeta {
    rel: PathBuf,
    mode: Mode,
    times: Timestamps,
}

#[derive(Debug, Default)]
struct Queue {
    tasks: VecDeque<Task>,
    pending: usize,
    error: Option<CowError>,
    dirs: Vec<DirMeta>,
}

#[derive(Debug)]
struct Shared {
    queue: Mutex<Queue>,
    wake: Condvar,
}

#[derive(Debug, Default, Clone, Copy)]
struct Totals {
    files_cloned: u64,
    files_copied: u64,
    bytes_cloned: u64,
    bytes_copied: u64,
    dirs: u64,
    symlinks: u64,
    sockets_skipped: u64,
}

struct Outcome {
    children: Vec<Task>,
    dir: DirMeta,
}

fn run_workers(state: &Shared, policy: CowPolicy, jobs: usize) -> Result<Vec<Totals>, CowError> {
    if jobs == 1 {
        return Ok(vec![worker(state, policy)]);
    }
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(jobs);
        for index in 0..jobs {
            let name = format!("velnor-cow-{index}");
            let handle = std::thread::Builder::new()
                .name(name)
                .spawn_scoped(scope, || worker(state, policy));
            match handle {
                Ok(handle) => handles.push(handle),
                Err(error) => return Err(CowError::io("<thread>", error)),
            }
        }
        handles
            .into_iter()
            .map(|handle| {
                handle.join().map_err(|_| {
                    CowError::io("<thread>", io::Error::other("clone worker panicked"))
                })
            })
            .collect()
    })
}

fn worker(state: &Shared, policy: CowPolicy) -> Totals {
    let mut totals = Totals::default();
    while let Some(task) = next_task(state) {
        match process_dir(task, policy, &mut totals) {
            Ok(outcome) => publish(state, outcome),
            Err(error) => {
                fail(state, error);
                return totals;
            }
        }
    }
    totals
}

fn next_task(state: &Shared) -> Option<Task> {
    let mut queue = state.queue.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if queue.error.is_some() || queue.pending == 0 {
            return None;
        }
        if let Some(task) = queue.tasks.pop_front() {
            return Some(task);
        }
        queue = state
            .wake
            .wait(queue)
            .unwrap_or_else(PoisonError::into_inner);
    }
}

fn publish(state: &Shared, outcome: Outcome) {
    let mut queue = state.queue.lock().unwrap_or_else(PoisonError::into_inner);
    let added = outcome.children.len();
    queue.tasks.extend(outcome.children);
    queue.dirs.push(outcome.dir);
    queue.pending = queue.pending + added - 1;
    state.wake.notify_all();
}

fn fail(state: &Shared, error: CowError) {
    let mut queue = state.queue.lock().unwrap_or_else(PoisonError::into_inner);
    if queue.error.is_none() {
        queue.error = Some(error);
    }
    queue.tasks.clear();
    queue.pending -= 1;
    state.wake.notify_all();
}

fn process_dir(task: Task, policy: CowPolicy, totals: &mut Totals) -> Result<Outcome, CowError> {
    let dir = Dir::read_from(&task.src).map_err(|error| CowError::io(&task.rel, error))?;
    let mut children = Vec::new();
    for entry in dir {
        let entry = entry.map_err(|error| CowError::io(&task.rel, error))?;
        let name = entry.file_name();
        if is_dot(name) {
            continue;
        }
        let rel = join_rel(&task.rel, name);
        let stat = statat(&task.src, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(|error| CowError::io(&rel, error))?;
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory => children.push(make_dir(&task, name, &rel, totals)?),
            FileType::RegularFile => clone_file(&task, name, &rel, &stat, policy, totals)?,
            FileType::Symlink => copy_symlink(&task, name, &rel, totals)?,
            FileType::Socket => totals.sockets_skipped += 1,
            _ => return Err(CowError::UnsupportedEntry { path: rel }),
        }
    }
    let stat = fstat(&task.src).map_err(|error| CowError::io(&task.rel, error))?;
    let dir = DirMeta {
        rel: task.rel,
        mode: Mode::from_raw_mode(stat.st_mode),
        times: timestamps(&stat),
    };
    Ok(Outcome { children, dir })
}

fn make_dir(task: &Task, name: &CStr, rel: &Path, totals: &mut Totals) -> Result<Task, CowError> {
    mkdirat(&task.dst, name, Mode::RWXU).map_err(|error| CowError::io(rel, error))?;
    let src = open_dir_in(&task.src, name).map_err(|error| CowError::io(rel, error))?;
    let dst = open_dir_in(&task.dst, name).map_err(|error| CowError::io(rel, error))?;
    totals.dirs += 1;
    Ok(Task {
        src,
        dst,
        rel: rel.to_path_buf(),
    })
}

fn clone_file(
    task: &Task,
    name: &CStr,
    rel: &Path,
    stat: &Stat,
    policy: CowPolicy,
    totals: &mut Totals,
) -> Result<(), CowError> {
    let size = stat.st_size.max(0).cast_unsigned();
    let cloned = match reflink::reflink(&task.src, &task.dst, name) {
        Ok(()) => true,
        Err(ReflinkFailure::Unsupported { source }) => match policy {
            CowPolicy::StrictReflink => {
                return Err(CowError::ReflinkUnsupported {
                    path: rel.to_path_buf(),
                    source,
                });
            }
            CowPolicy::Fallback => {
                copy_file(&task.src, &task.dst, name, rel)?;
                false
            }
        },
        Err(ReflinkFailure::Failed { source }) => return Err(CowError::io(rel, source)),
    };
    if cloned {
        totals.files_cloned += 1;
        totals.bytes_cloned += size;
    } else {
        totals.files_copied += 1;
        totals.bytes_copied += size;
    }
    finalize_file(&task.dst, name, rel, stat)
}

fn copy_symlink(task: &Task, name: &CStr, rel: &Path, totals: &mut Totals) -> Result<(), CowError> {
    #[cfg(target_os = "macos")]
    {
        let flags = velnor_sys::CloneFlags::NOFOLLOW.union(velnor_sys::CloneFlags::NOOWNERCOPY);
        if velnor_sys::clonefileat(task.src.as_fd(), name, task.dst.as_fd(), name, flags).is_ok() {
            totals.symlinks += 1;
            return Ok(());
        }
    }
    let target =
        readlinkat(&task.src, name, Vec::new()).map_err(|error| CowError::io(rel, error))?;
    symlinkat(target.as_c_str(), &task.dst, name).map_err(|error| CowError::io(rel, error))?;
    totals.symlinks += 1;
    Ok(())
}
