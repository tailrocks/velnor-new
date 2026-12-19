// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use nix::unistd::Pid;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use velnor_model::BUILT_OUTPUT;

use super::append_outputs;
use super::early_list::{EarlyList, StopOnDrop};
use super::pump::{Capture, pump_counted};
use super::run_signals::{forward, wait_for_exit};
use crate::cli::RunArgs;
use crate::escape::stderr_line;
use crate::setup::DoctestCount;
use crate::stream::separate_group;
use crate::tests_run::{TestCounts, apply_runnable, built, output_lines, runs_nextest};

const TEMP_VARIABLE: &str = "RUNNER_TEMP";
const LOG_FILE: &str = "velnor-run.log";
const NOT_FOUND: u8 = 127;
const NOT_RUNNABLE: u8 = 126;
const SIGNAL_BASE: i32 = 128;
const PUMP_GRACE: Duration = Duration::from_secs(2);
const TERMINAL_VARIABLE: &str = "VELNOR_CI_RUN_TERMINAL";
const CONTROLLING_TERMINAL: &str = "/dev/tty";
const STEP_FILE_VARIABLES: &[&str] = &[
    "GITHUB_OUTPUT",
    "GITHUB_ENV",
    "GITHUB_PATH",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_STATE",
];
const PUMP_GRACE_VARIABLE: &str = "VELNOR_CI_RUN_PUMP_GRACE_MS";

struct Pumps {
    receiver: mpsc::Receiver<(usize, bool)>,
    slots: Vec<Arc<Mutex<Capture>>>,
}

fn pump_grace() -> Duration {
    std::env::var(PUMP_GRACE_VARIABLE)
        .ok()
        .and_then(|millis| millis.parse().ok())
        .map_or(PUMP_GRACE, Duration::from_millis)
}

fn log_path() -> Result<PathBuf, (u8, String)> {
    std::env::var_os(TEMP_VARIABLE)
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(LOG_FILE))
        .ok_or_else(|| (2, format!("{TEMP_VARIABLE} is not set")))
}

fn open_log(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    Ok(file)
}

pub(super) fn run(args: &RunArgs) -> ExitCode {
    match execute(args) {
        Ok(code) => ExitCode::from(code),
        Err((code, message)) => {
            eprintln!("{}", stderr_line(&message));
            ExitCode::from(code)
        }
    }
}

pub(super) fn execute(args: &RunArgs) -> Result<u8, (u8, String)> {
    let path = log_path()?;
    let started = Instant::now();
    let mut invocation =
        super::recording::start_invocation(super::recording::cargo_command(&args.command))
            .map_err(|e| (2, e.to_string()))?;
    let launch_cwd = super::current_dir().map_err(|e| (2, e.to_string()))?;
    let provenance =
        crate::provenance::Pending::start(&launch_cwd, &invocation.argv, &invocation.execution);
    let graph_environment = super::recording::graph_environment(&launch_cwd, &invocation.argv);
    let mut log =
        open_log(&path).map_err(|e| (2, format!("cannot open {}: {e}", path.display())))?;
    let write_error = |e: std::io::Error| (2, format!("cannot write {}: {e}", path.display()));
    writeln!(
        log,
        "velnor-ci run: {} ({} arguments)",
        args.command[0],
        args.command.len() - 1
    )
    .map_err(write_error)?;
    invocation.log_start =
        usize::try_from(log.metadata().map_err(write_error)?.len()).unwrap_or(usize::MAX);
    let signals = Signals::new([SIGINT, SIGTERM])
        .map_err(|e| (2, format!("cannot watch for SIGINT and SIGTERM: {e}")))?;
    let archives = super::archive_witness::ArchiveWitness::start(&args.command);
    let git = super::git_witness::GitWitness::start(&args.command);
    let (mut child, own_group) = spawn_child(&args.command)?;
    let pid = i32::try_from(child.id()).map(Pid::from_raw).ok();
    let log = Arc::new(Mutex::new(log));
    let doctests = Arc::new(Mutex::new(DoctestCount::default()));
    let early = runs_nextest(&args.command).then(|| Arc::new(EarlyList::new(&args.command)));
    let _stop_early = early.as_ref().map(StopOnDrop::new);
    let Pumps { receiver, slots } = start_pumps(
        &mut child,
        &log,
        &doctests,
        args.require_doctests,
        early.as_ref(),
    );
    let handle = signals.handle();
    let exited = Arc::new(AtomicBool::new(false));
    forward(signals, pid, own_group, early.clone(), Arc::clone(&exited));
    let (status, ended) = wait_for_exit(&mut child, &exited, early.is_none().then_some(&handle));
    let status = status.map_err(|e| (2, format!("cannot wait for {}: {e}", args.command[0])))?;
    let mut code = exit_code(status);
    if runs_nextest(&args.command) {
        append_outputs(&format!("{BUILT_OUTPUT}={}\n", built(code)))
            .map_err(|e| (2, format!("cannot write the step output: {e}")))?;
    }
    let (lost, console, counts) = collect(&receiver, &slots, &mut invocation);
    if !invocation.capture_complete {
        eprintln!(
            "velnor-ci: output capture incomplete; a stream did not reach EOF before the deadline"
        );
    }
    let wanted = invocation.capture_complete && counts.is_some();
    let listing = early.map(|early| early.finish(wanted, ended));
    handle.close();
    if wanted
        && let Some(listing) = listing
        && let Some(counts) = counts
    {
        let counts = apply_runnable(counts, listing);
        append_outputs(&output_lines(counts))
            .map_err(|e| (2, format!("cannot write the step output: {e}")))?;
    }
    let ran = doctests
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .ran();
    if code == 0 && args.require_doctests && ran == 0 {
        eprintln!("velnor-ci: the command ran 0 doctests, so this step checked nothing");
        code = 1;
    }
    code = console_exit(code, console);
    invocation.graph_environment = graph_environment.filter(|before| {
        super::recording::graph_environment(&launch_cwd, &invocation.argv).as_ref() == Some(before)
    });
    if code == 0 && invocation.capture_complete {
        invocation.provenance = provenance.and_then(|pending| {
            pending.finish(&launch_cwd, &invocation.argv, &invocation.execution)
        });
    }
    let mut log = log
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    invocation.verified_download_archives = archives.finish();
    invocation.verified_git_downloads = git.finish();
    save_invocation(&mut invocation, &mut log, started, lost, code, &path)
}

fn save_invocation(
    invocation: &mut crate::telemetry::Invocation,
    log: &mut std::fs::File,
    started: Instant,
    mut lost: Option<std::io::Error>,
    code: i32,
    path: &Path,
) -> Result<u8, (u8, String)> {
    let write_error =
        |error: std::io::Error| (2, format!("cannot write {}: {error}", path.display()));
    if let Err(error) = writeln!(log, "velnor-ci run: exit {code}") {
        lost = lost.or(Some(error));
    }
    invocation.log_end =
        usize::try_from(log.metadata().map_err(write_error)?.len()).unwrap_or(usize::MAX);
    invocation.seconds = started.elapsed().as_secs_f64();
    if let Err(error) = super::recording::save_invocation(invocation) {
        if code == 0 {
            return Err((2, error.to_string()));
        }
        eprintln!("{}", stderr_line(&error.to_string()));
    }
    match lost {
        Some(error) if code == 0 => Err(write_error(error)),
        Some(error) => {
            eprintln!(
                "{}",
                stderr_line(&format!("cannot write {}: {error}", path.display()))
            );
            Ok(u8::try_from(code).unwrap_or(1))
        }
        None => Ok(u8::try_from(code).unwrap_or(1)),
    }
}

fn console_exit(code: i32, console: Option<std::io::Error>) -> i32 {
    if let Some(error) = console {
        writeln!(
            std::io::stderr(),
            "velnor-ci: cannot write the command output: {error}"
        )
        .ok();
        if code == 0 {
            return 2;
        }
    }
    code
}

fn has_terminal() -> bool {
    match std::env::var(TERMINAL_VARIABLE).as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => OpenOptions::new()
            .read(true)
            .open(CONTROLLING_TERMINAL)
            .is_ok(),
    }
}

fn spawn_child(argv: &[String]) -> Result<(std::process::Child, bool), (u8, String)> {
    let cargo = Path::new(&argv[0])
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "cargo" || name.starts_with("cargo-"));
    if cargo && argv.iter().any(|arg| arg == "--quiet" || arg == "-q") {
        return Err((
            2,
            "quiet commands cannot provide cache compilation evidence".to_owned(),
        ));
    }
    let own_group = separate_group(has_terminal());
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env("CARGO_TERM_QUIET", "false")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::cargo_run::leave_cargo_run(&mut command);
    super::mbx_reports::assign(&mut command, argv);
    if runs_nextest(argv) {
        for name in STEP_FILE_VARIABLES.iter().copied() {
            command.env_remove(name);
        }
    }
    if own_group {
        command.process_group(0);
    }
    let child = command.spawn().map_err(|e| {
        let code = if e.kind() == std::io::ErrorKind::NotFound {
            NOT_FOUND
        } else {
            NOT_RUNNABLE
        };
        (code, format!("cannot run {}: {e}", argv[0]))
    })?;
    Ok((child, own_group))
}

fn collect(
    receiver: &mpsc::Receiver<(usize, bool)>,
    slots: &[Arc<Mutex<Capture>>],
    invocation: &mut crate::telemetry::Invocation,
) -> (
    Option<std::io::Error>,
    Option<std::io::Error>,
    Option<TestCounts>,
) {
    let deadline = Instant::now() + pump_grace();
    let mut completed = 0;
    let mut counts = None;
    for _ in 0..slots.len() {
        match receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((_, complete)) => completed += usize::from(complete),
            Err(_) => break,
        }
    }
    invocation.capture_complete = completed == slots.len();
    let mut failure = None;
    let mut console = None;
    for slot in slots {
        let captured = std::mem::take(
            &mut *slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        counts = captured.counts.or(counts);
        failure = failure.or(captured.failure);
        console = console.or(captured.console);
        invocation.artifacts.extend(captured.observations.artifacts);
        invocation
            .build_scripts
            .extend(captured.observations.build_scripts);
        invocation
            .progress
            .get_or_insert_with(Vec::new)
            .extend(captured.observations.progress);
        invocation.dirty.extend(captured.observations.dirty);
        invocation.tests.extend(captured.observations.tests);
        invocation.rejected += captured.observations.rejected;
    }
    (failure, console, counts)
}

#[cfg(unix)]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|signal| SIGNAL_BASE + signal))
        .unwrap_or(1)
}

#[cfg(not(unix))]
fn exit_code(status: std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

fn watch_stream(
    slots: &mut Vec<Arc<Mutex<Capture>>>,
    from: impl Read + Send + 'static,
    to: impl Write + Send + 'static,
    log: &Arc<Mutex<std::fs::File>>,
    count: Option<Arc<Mutex<DoctestCount>>>,
    early: Option<Arc<EarlyList>>,
    done: &mpsc::Sender<(usize, bool)>,
) {
    let capture = Arc::new(Mutex::new(Capture::default()));
    let index = slots.len();
    slots.push(Arc::clone(&capture));
    let log = Arc::clone(log);
    let done = done.clone();
    thread::spawn(move || {
        let complete = pump_counted(from, to, &log, count.as_deref(), early.as_deref(), &capture);
        done.send((index, complete)).ok();
    });
}

fn start_pumps(
    child: &mut std::process::Child,
    log: &Arc<Mutex<std::fs::File>>,
    doctests: &Arc<Mutex<DoctestCount>>,
    require_doctests: bool,
    early: Option<&Arc<EarlyList>>,
) -> Pumps {
    let (sender, receiver) = mpsc::channel();
    let mut slots = Vec::new();
    if let Some(from) = child.stdout.take() {
        let counted = require_doctests.then(|| Arc::clone(doctests));
        watch_stream(
            &mut slots,
            from,
            std::io::stdout(),
            log,
            counted,
            early.cloned(),
            &sender,
        );
    }
    if let Some(from) = child.stderr.take() {
        watch_stream(
            &mut slots,
            from,
            std::io::stderr(),
            log,
            None,
            early.cloned(),
            &sender,
        );
    }
    drop(sender);
    Pumps { receiver, slots }
}
