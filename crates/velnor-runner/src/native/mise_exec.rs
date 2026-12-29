// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[cfg(target_os = "linux")]
use std::path::Path;
use std::path::PathBuf;

use anyhow::Result;
use clap::Args;

#[cfg(target_os = "linux")]
use std::process::ExitCode;

#[cfg(target_os = "linux")]
use anyhow::{Context, ensure};

#[derive(Debug, Args)]
pub struct MiseExecArgs {
    #[arg(
        long,
        value_name = "DIR",
        help = "Directory the command may write below"
    )]
    pub write: Vec<PathBuf>,
    #[arg(long, value_name = "PATH", help = "argv[0] the command receives")]
    pub arg0: Option<String>,
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn run(_args: &MiseExecArgs) -> Result<std::process::ExitCode> {
    anyhow::bail!("mise-exec needs Linux")
}

#[cfg(target_os = "linux")]
fn confine(directories: &[PathBuf]) -> Result<()> {
    use landlock::{
        ABI, AccessFs, CompatLevel, Compatible, PathBeneath, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus,
    };
    use rustix::fs::{FileType, Mode, OFlags, fstat, open};

    let write = AccessFs::from_write(ABI::V3);
    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(write)
        .context("request the Landlock write accesses")?
        .create()
        .context("create the Landlock ruleset")?;
    for directory in directories {
        let descriptor = open(
            directory,
            OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::DIRECTORY,
            Mode::empty(),
        )
        .with_context(|| format!("open the writable directory {}", directory.display()))?;
        let stats = fstat(&descriptor)
            .with_context(|| format!("stat the writable directory {}", directory.display()))?;
        ensure!(
            FileType::from_raw_mode(stats.st_mode) == FileType::Directory,
            "{} is not a directory",
            directory.display()
        );
        ruleset = ruleset
            .add_rule(PathBeneath::new(descriptor, write))
            .with_context(|| format!("allow writes below {}", directory.display()))?;
    }
    let null = open(
        Path::new("/dev/null"),
        OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW,
        Mode::empty(),
    )
    .context("open /dev/null for the Landlock ruleset")?;
    ruleset = ruleset
        .add_rule(PathBeneath::new(null, write & AccessFs::from_file(ABI::V3)))
        .context("allow writes to /dev/null")?;
    let status = ruleset
        .restrict_self()
        .context("enforce the Landlock ruleset")?;
    ensure!(
        status.ruleset == RulesetStatus::FullyEnforced,
        "the mise Landlock ruleset is not fully enforced"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn run(args: &MiseExecArgs) -> Result<ExitCode> {
    use std::os::unix::process::CommandExt;

    confine(&args.write)?;
    let (program, rest) = args
        .command
        .split_first()
        .context("mise-exec has no command")?;
    let mut command = std::process::Command::new(program);
    if let Some(arg0) = &args.arg0 {
        command.arg0(arg0);
    }
    command.args(rest);
    let error = command.exec();
    Err(anyhow::anyhow!("exec {program}: {error}"))
}
