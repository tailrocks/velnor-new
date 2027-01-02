// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod cleanup;
mod containment;
mod destination;
mod fsutil;
mod reflink;
mod tree;

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};

use rustix::fd::OwnedFd;
use rustix::fs::{Mode, Stat, Timestamps, fstat};
use rustix::process::{Resource, getrlimit};

use crate::error::CowError;
use crate::walk::DirWalker;
use containment::inside_source;
use destination::Destination;
use fsutil::{dev_ino, open_dir_at};

const MAX_JOBS: usize = 32;
const RESERVED_FDS: u64 = 48;
const FDS_PER_WORKER: u64 = 8;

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

struct CloneRequest<'a> {
    src_fd: OwnedFd,
    root_stat: &'a Stat,
    src: &'a Path,
    dst: &'a Path,
    root_fd: OwnedFd,
    destination: Destination,
    policy: CowPolicy,
    jobs: usize,
}

impl CowEngine {
    pub fn clone_tree(
        src: &Path,
        dst: &Path,
        policy: CowPolicy,
        jobs: usize,
    ) -> Result<CloneReport, CowError> {
        let jobs = effective_jobs(jobs);
        let src_fd = open_dir_at(src).map_err(|error| CowError::io(src, error))?;
        let root_stat = fstat(&src_fd).map_err(|error| CowError::io(src, error))?;
        let resolved = containment::resolve_destination(dst)?;
        containment::ensure_outside(&root_stat, src, dst, &resolved.path)?;
        if let Some(check) = &resolved.check {
            containment::ensure_outside(&root_stat, src, dst, check)?;
        }
        let created = destination::create(&resolved.path, dst)?;
        if created.destination.ident == dev_ino(&root_stat) {
            return Err(inside_source(src, dst));
        }
        clone_into(CloneRequest {
            src_fd,
            root_stat: &root_stat,
            src,
            dst,
            root_fd: created.root_fd,
            destination: created.destination,
            policy,
            jobs,
        })
    }
}

fn effective_jobs(requested: usize) -> usize {
    let soft_limit = getrlimit(Resource::Nofile).current.unwrap_or(u64::MAX);
    let by_descriptors = soft_limit.saturating_sub(RESERVED_FDS) / FDS_PER_WORKER;
    let max_jobs = u64::try_from(MAX_JOBS).unwrap_or(u64::MAX);
    let cap = usize::try_from(by_descriptors.min(max_jobs)).unwrap_or(MAX_JOBS);
    requested.clamp(1, cap.max(1))
}

fn clone_into(request: CloneRequest<'_>) -> Result<CloneReport, CowError> {
    let CloneRequest {
        src_fd,
        root_stat,
        src,
        dst,
        root_fd,
        destination,
        policy,
        jobs,
    } = request;
    let dst_ident = destination.ident;
    let state = Shared {
        roots: Roots {
            src: src_fd,
            dst: root_fd,
        },
        src_root: src.to_path_buf(),
        dst_root: dst.to_path_buf(),
        dst_ident,
        queue: Mutex::new(Queue {
            tasks: VecDeque::from([Task {
                rel: PathBuf::new(),
                ident: Some(dev_ino(root_stat)),
            }]),
            pending: 1,
            error: None,
            dirs: Vec::new(),
        }),
        wake: Condvar::new(),
    };
    match run_clone(state, root_stat, dst, &destination, policy, jobs) {
        Ok(report) => Ok(report),
        Err(original) => Err(with_cleanup(original, &destination)),
    }
}

fn run_clone(
    state: Shared,
    root_stat: &Stat,
    dst: &Path,
    destination: &Destination,
    policy: CowPolicy,
    jobs: usize,
) -> Result<CloneReport, CowError> {
    let totals = run_workers(&state, policy, jobs)?;
    let mut queue = state
        .queue
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(error) = queue.error {
        return Err(error);
    }
    fsutil::finalize_dirs(
        &state.roots.dst,
        root_stat,
        destination.ident,
        dst,
        &mut queue.dirs,
    )?;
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

fn with_cleanup(original: CowError, destination: &Destination) -> CowError {
    match cleanup::cleanup_tree(destination) {
        Ok(()) => original,
        Err(cleanup) => CowError::CleanupFailed {
            original: Box::new(original),
            cleanup: Box::new(cleanup),
        },
    }
}

#[derive(Debug)]
struct Roots {
    src: OwnedFd,
    dst: OwnedFd,
}

#[derive(Debug)]
struct Task {
    rel: PathBuf,
    ident: Option<(u64, u64)>,
}

#[derive(Debug)]
struct DirMeta {
    rel: PathBuf,
    ident: (u64, u64),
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
    roots: Roots,
    src_root: PathBuf,
    dst_root: PathBuf,
    dst_ident: (u64, u64),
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
    let mut src_walker = DirWalker::new(&state.roots.src, false);
    let mut dst_walker = DirWalker::new(&state.roots.dst, false);
    let mut totals = Totals::default();
    while let Some(task) = next_task(state) {
        match process_task(
            state,
            &mut src_walker,
            &mut dst_walker,
            &task,
            policy,
            &mut totals,
        ) {
            Ok(outcome) => publish(state, outcome),
            Err(error) => {
                fail(state, error);
                return totals;
            }
        }
    }
    totals
}

fn process_task(
    state: &Shared,
    src_walker: &mut DirWalker<'_>,
    dst_walker: &mut DirWalker<'_>,
    task: &Task,
    policy: CowPolicy,
    totals: &mut Totals,
) -> Result<Outcome, CowError> {
    let src = src_walker
        .open(&task.rel)
        .map_err(|error| CowError::io(&task.rel, error))?;
    let opened = fstat(&src).map_err(|error| CowError::io(&task.rel, error))?;
    if dev_ino(&opened) == state.dst_ident {
        return Err(inside_source(&state.src_root, &state.dst_root));
    }
    if let Some(expected) = task.ident
        && dev_ino(&opened) != expected
    {
        return Err(CowError::io(
            &task.rel,
            io::Error::new(
                io::ErrorKind::InvalidData,
                "source directory changed during clone",
            ),
        ));
    }
    let dst = dst_walker
        .open(&task.rel)
        .map_err(|error| CowError::io(&task.rel, error))?;
    tree::process_dir(&task.rel, &src, &dst, state, policy, totals)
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
