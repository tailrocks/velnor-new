// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use tokio::signal::unix::{Signal, SignalKind, signal};
use uuid::Uuid;

use crate::broker::{Broker, StoreWriter, TrustedFacts};
use crate::context_value::ordinal_ignore_case_eq;
use crate::exec::{
    AdapterRegistry, JobCancel, JobResult, RunOptions, StdoutSink, run_job, tool_cache_from_env,
};
use crate::job_message::AgentJobRequestMessage;
use crate::lifecycle::{AdapterSource, RunJitOptions, run_jit};
use crate::native::Umask;
use crate::protocol::{BLOCK_BUDGET, RetryDelays, RunnerOs};
use crate::sandbox::{ApplyArgs, CleanupArgs, SandboxArgs};
use crate::secret::Secret;
use crate::started::Started;
use crate::store::store_root;

const USAGE_ERROR: u8 = 2;
const FORCED_EXIT: u8 = 130;
const JOB_MESSAGE_TYPE: &str = "PipelineAgentJobRequest";
const LIFECYCLE_ERROR: u8 = 1;
const RENEW_INTERVAL: Duration = Duration::from_secs(60);
const RENEW_LOCK_GRACE: Duration = Duration::from_secs(300);
const CANCEL_TIMEOUT_FLOOR: Duration = Duration::from_secs(60);
const CANCEL_POLL_ERROR_DELAY: Duration = Duration::from_secs(2);
const SESSION_RETRY_INTERVAL: Duration = Duration::from_secs(30);
const SESSION_CLOSE_TIMEOUT: Duration = Duration::from_secs(30);
const REPORT_BUDGET: Duration = Duration::from_secs(10);
const UPLOAD_DRAIN_BUDGET: Duration = Duration::from_secs(600);
const FEED_FLUSH_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Parser)]
#[command(
    name = "velnor-runner",
    version,
    about = "Velnor self-hosted GitHub Actions runner"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    #[command(
        about = "Run a saved job message on this machine without GitHub",
        after_help = "A SIGTERM, SIGINT or SIGHUP cancels the job; a second signal ends the runner.\n\nExit codes:\n  0    the job succeeded\n  1    the job failed or was cancelled\n  2    usage error or an unreadable job message\n  130  a second signal ended the runner"
    )]
    Exec(ExecArgs),
    #[command(
        about = "Wait for one job from GitHub with a JIT configuration, run it and exit",
        after_help = "A SIGTERM or SIGINT shuts the runner down: the running step is cancelled, the job is completed as failed and every later step is skipped."
    )]
    Run(RunArgs),
    #[command(
        about = "Run a command in the job sandbox: a constructed root, its own mount and pid namespaces, a cgroup and a disk limit",
        after_help = "Linux only, as root. The exit code is the one of the command.\n\nExit codes:\n  2    the sandbox could not start the command"
    )]
    Sandbox(SandboxArgs),
    #[command(
        name = "sandbox-cleanup",
        about = "Remove the cgroup and the directories of one job, or of every job, after killing what still runs in them",
        after_help = "Linux only, as root. Exit code 0 means nothing of the job is left."
    )]
    SandboxCleanup(CleanupArgs),
    #[command(name = "sandbox-apply", hide = true)]
    SandboxApply(ApplyArgs),
}

#[derive(Debug, Args)]
pub struct RunArgs {
    #[arg(
        long,
        value_name = "VALUE",
        help = "Where to read the encoded_jit_config from: @FILE (deleted after it is read) or - for standard input"
    )]
    pub jit: Secret<String>,
    #[arg(
        long,
        value_name = "DIR",
        default_value = "_work",
        help = "Directory for the job workspace and temp files"
    )]
    pub work_dir: PathBuf,
}

#[derive(Debug, Args)]
pub struct ExecArgs {
    #[arg(long, value_name = "FILE", help = "JSON file with the job message")]
    pub job: PathBuf,
    #[arg(
        long,
        value_name = "DIR",
        help = "Workspace directory of the job (default: a fresh directory removed after the run)"
    )]
    pub workspace: Option<PathBuf>,
    #[arg(
        long,
        value_name = "DIR",
        help = "Runner temp directory of the job (default: a fresh directory removed after the run)"
    )]
    pub temp: Option<PathBuf>,
    #[arg(
        long,
        value_name = "FILE",
        help = "JSON file with the facts the host verified; without it the facts come from the job message"
    )]
    pub trusted: Option<PathBuf>,
}

fn message_adapters(message: &AgentJobRequestMessage, umask: Umask) -> AdapterRegistry {
    match TrustedFacts::from_job_message(message) {
        Ok(facts) => crate::native::registry(
            StoreWriter::InProcess(Broker::new(facts, store_root())),
            umask,
        ),
        Err(error) => crate::native::registry(StoreWriter::Unavailable(error.to_string()), umask),
    }
}

fn adapters_for(
    message: &AgentJobRequestMessage,
    trusted: Option<&Path>,
    umask: Umask,
) -> Result<AdapterRegistry> {
    let Some(path) = trusted else {
        return Ok(message_adapters(message, umask));
    };
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let store = StoreWriter::InProcess(Broker::new(TrustedFacts::parse(&bytes)?, store_root()));
    Ok(crate::native::registry(store, umask))
}

fn absolute(path: &Path) -> Result<PathBuf> {
    std::path::absolute(path).with_context(|| format!("resolve {}", path.display()))
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let root = &self.0;
        if let Err(error) = std::fs::remove_dir_all(root)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("warning: remove {}: {error}", root.display());
        }
    }
}

fn options(args: &ExecArgs) -> Result<(RunOptions, Scratch)> {
    let root = std::env::temp_dir().join(format!("velnor-exec-{}", Uuid::new_v4()));
    let scratch = Scratch(root.clone());
    let workspace = match &args.workspace {
        Some(workspace) => absolute(workspace)?,
        None => root.join("workspace"),
    };
    let temp = match &args.temp {
        Some(temp) => absolute(temp)?,
        None => root.join("temp"),
    };
    let options = RunOptions {
        workspace,
        temp,
        tool_cache: tool_cache_from_env()?.unwrap_or_else(|| root.join("_tool")),
        runner_name: "velnor-exec".to_owned(),
        os: RunnerOs::detect()?,
    };
    Ok((options, scratch))
}

struct Signals {
    terminate: Signal,
    interrupt: Signal,
    hangup: Signal,
}

impl Signals {
    fn listen() -> Result<Self> {
        Ok(Self {
            terminate: signal(SignalKind::terminate()).context("listen for SIGTERM")?,
            interrupt: signal(SignalKind::interrupt()).context("listen for SIGINT")?,
            hangup: signal(SignalKind::hangup()).context("listen for SIGHUP")?,
        })
    }

    async fn next(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
            _ = self.hangup.recv() => {}
        }
    }
}

fn cancel_on_signal() -> Result<JobCancel> {
    let mut terminate = signal(SignalKind::terminate()).context("listen for SIGTERM")?;
    let mut interrupt = signal(SignalKind::interrupt()).context("listen for SIGINT")?;
    let cancel = JobCancel::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        trigger.shutdown();
    });
    Ok(cancel)
}

async fn exec(args: &ExecArgs, umask: Umask, started: Started) -> Result<ExitCode> {
    let body = std::fs::read_to_string(&args.job)
        .with_context(|| format!("read {}", args.job.display()))?;
    let message = AgentJobRequestMessage::parse_json(&body)?;
    anyhow::ensure!(
        ordinal_ignore_case_eq(&message.message_type, JOB_MESSAGE_TYPE),
        "{} is not a {JOB_MESSAGE_TYPE} job message (MessageType is {:?})",
        args.job.display(),
        message.message_type
    );
    let (options, _scratch) = options(args)?;
    let mut signals = Signals::listen()?;
    let cancel = JobCancel::new();
    let adapters = adapters_for(&message, args.trusted.as_deref(), umask)?;
    let mut sink = StdoutSink;
    started.announce();
    let job = run_job(&message, &options, &adapters, &mut sink, cancel.clone());
    let escalation = async {
        signals.next().await;
        cancel.cancel();
        signals.next().await;
    };
    tokio::select! {
        run = job => Ok(match run.result {
            JobResult::Succeeded => ExitCode::SUCCESS,
            JobResult::Failed | JobResult::Cancelled => ExitCode::FAILURE,
        }),
        () = escalation => {
            eprintln!("terminated by a second signal");
            Ok(ExitCode::from(FORCED_EXIT))
        }
    }
}

fn read_jit_file(path: &str) -> Result<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed())
        .open(path);
    let mut file = match opened {
        Ok(file) => file,
        Err(error) => {
            let is_link = std::fs::symlink_metadata(path)
                .is_ok_and(|metadata| metadata.file_type().is_symlink());
            if is_link {
                bail!("--jit @{path}: the path is a symbolic link; pass the file itself");
            }
            return Err(error).with_context(|| format!("read {path}"));
        }
    };
    let mut text = String::new();
    file.read_to_string(&mut text)
        .with_context(|| format!("read {path}"))?;
    Ok(text)
}

fn jit_value(source: &str) -> Result<String> {
    let text = if source == "-" {
        let text = std::io::read_to_string(std::io::stdin())
            .context("read the JIT configuration from standard input")?;
        let null = std::fs::File::open("/dev/null").context("open /dev/null")?;
        rustix::stdio::dup2_stdin(&null).context("close the standard input after the read")?;
        text
    } else if let Some(path) = source.strip_prefix('@') {
        let text = read_jit_file(path)?;
        std::fs::remove_file(path).with_context(|| format!("remove the JIT file {path}"))?;
        text
    } else {
        bail!(
            "--jit takes @FILE or - for standard input; an inline value would show the key in the process list"
        );
    };
    Ok(text.trim().to_owned())
}

async fn run_command(args: &RunArgs, umask: Umask, started: Started) -> Result<ExitCode> {
    let jit = Secret::new(jit_value(args.jit.expose())?);
    let os = RunnerOs::detect()?;
    let shutdown = cancel_on_signal()?;
    let options = RunJitOptions {
        jit,
        work_dir: args.work_dir.clone(),
        shutdown,
        renew_interval: RENEW_INTERVAL,
        renew_lock_grace: RENEW_LOCK_GRACE,
        cancel_timeout_floor: CANCEL_TIMEOUT_FLOOR,
        upload_block_budget: BLOCK_BUDGET,
        cancel_poll_error_delay: CANCEL_POLL_ERROR_DELAY,
        session_retry_interval: SESSION_RETRY_INTERVAL,
        session_close_timeout: SESSION_CLOSE_TIMEOUT,
        report_budget: REPORT_BUDGET,
        upload_drain_budget: UPLOAD_DRAIN_BUDGET,
        feed_flush_interval: FEED_FLUSH_INTERVAL,
        retry_delays: RetryDelays::default(),
        tool_cache: tool_cache_from_env()?,
        os,
        adapters: AdapterSource::new(move |message| message_adapters(message, umask)),
        started,
    };
    Ok(match run_jit(options).await {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(LIFECYCLE_ERROR)
        }
    })
}

fn with_runtime(task: impl Future<Output = Result<ExitCode>>) -> Result<ExitCode> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("start the async runtime")?;
    let code = runtime.block_on(task);
    runtime.shutdown_background();
    code
}

#[cfg_attr(
    not(target_os = "linux"),
    expect(
        clippy::unnecessary_wraps,
        reason = "the descriptor sweep exists on Linux only, where it can fail"
    )
)]
fn adopt_started() -> Result<Started> {
    #[cfg(target_os = "linux")]
    crate::hardening::close_inherited_files(crate::started::inherited_descriptor())?;
    Ok(Started::from_environment())
}

fn run(cli: &Cli) -> Result<ExitCode> {
    let umask = Umask::read();
    match &cli.command {
        Command::Exec(args) => {
            let started = adopt_started()?;
            with_runtime(exec(args, umask, started))
        }
        Command::Run(args) => {
            let started = adopt_started()?;
            with_runtime(run_command(args, umask, started))
        }
        Command::Sandbox(args) => with_runtime(crate::sandbox::run(args)),
        Command::SandboxCleanup(args) => crate::sandbox::cleanup(args),
        Command::SandboxApply(args) => crate::sandbox::apply(args),
    }
}

pub fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    if let Err(error) = crate::hardening::make_non_dumpable() {
        eprintln!("error: {error:#}");
        return ExitCode::from(USAGE_ERROR);
    }
    let cli = Cli::parse();
    match run(&cli) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::from(USAGE_ERROR)
        }
    }
}
