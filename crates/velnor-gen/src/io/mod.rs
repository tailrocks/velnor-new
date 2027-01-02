// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::Command as Process;

pub use std::process::ExitCode as Exit;

use clap::{CommandFactory, FromArgMatches};
use velnor_model::{JOB_AUTHORITY_INVENTORY_PATH, RepoPath, RepoView, SAMPLES};
use velnor_rust::METADATA_PATH;

mod bless;
mod check;
mod error;
mod identity;
mod pin;
mod policy;
pub use identity::repository_name;
pub use policy::check as check_repository_policy;
mod read;
mod recorded;
mod ruleset;
mod sample;
mod stored;
mod tracked;
pub use tracked::{Listing, index_listing};
mod workflows;

use crate::cli::{Cli, Command, ReleaseCommand};
use crate::{
    Drift, JobAuthorityIdentity, check_tag, job_authority_identity, job_authority_workflows, notes,
    plan_generate,
};
pub use bless::{BLESS_REFUSAL, bless, files_under, load_sample, sample_dirs};
pub use check::{Cargo, check_metadata};
pub use error::Error;
use pin::{check_lock, pin_helper, with_running};
pub use pin::{lock_root, retry_download, write_lock};
pub use read::{add_manifests, add_module_files, read_files, view_of};
use read::{read_tracked, read_view, regular_file};
pub use recorded::{read_recorded_checkout, write_metadata};
pub use sample::{
    Recording, SAMPLE_REPOSITORY, SampleWriteOutcome, record_sample, recorded_files, recording_of,
    relocate_metadata, write_sample,
};
use stored::stored_bytes;
use tracked::tracked_sizes;
use workflows::{ENGINE_CONFIG, workflow_paths};

#[must_use]
pub fn version_text() -> String {
    format!("{} ({})", env!("CARGO_PKG_VERSION"), crate::build_commit())
}

pub fn parse_cli<I, T>(args: I) -> Result<Cli, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let matches = Cli::command()
        .version(version_text())
        .try_get_matches_from(args)?;
    Cli::from_arg_matches(&matches)
}

fn tag_verdict(tag: &str) -> Exit {
    match check_tag(env!("CARGO_PKG_VERSION"), tag) {
        Ok(message) => {
            println!("{message}");
            Exit::SUCCESS
        }
        Err(message) => {
            eprintln!("velnor-gen: {message}");
            Exit::from(1)
        }
    }
}

fn finish(result: Result<String, Error>) -> Exit {
    match result {
        Ok(message) => {
            println!("{message}");
            Exit::SUCCESS
        }
        Err(error) => {
            eprintln!("velnor-gen: {error}");
            Exit::from(2)
        }
    }
}

pub fn main() -> Exit {
    let cli = match parse_cli(std::env::args_os()) {
        Ok(cli) => cli,
        Err(error) => error.exit(),
    };
    match &cli.command {
        Command::RecordSample { checkout, name } => {
            return finish(
                record_sample(&cli.root, checkout, name).map(|outcome| match outcome {
                    SampleWriteOutcome::Recorded => format!("recorded {SAMPLES}/{name}"),
                    SampleWriteOutcome::RecordedWithCleanupFailure {
                        staging_path,
                        error,
                    } => format!(
                        "recorded {SAMPLES}/{name}; cleanup failed for {}: {error}",
                        staging_path.display()
                    ),
                }),
            );
        }
        Command::Bless => return finish(bless(&cli.root)),
        Command::PinHelper { version } => return finish(pin_helper(&cli.root, version)),
        Command::CheckTag { tag } => return tag_verdict(tag),
        Command::Release(ReleaseCommand::Ruleset) => return ruleset::print(&cli.root),
        Command::Release(ReleaseCommand::RulesetDrift { live }) => {
            return ruleset::drift(&cli.root, live);
        }
        Command::SuggestGroups => return suggest(&cli.root),
        Command::Generate | Command::Check { .. } => {}
    }
    match execute(&cli) {
        Ok((drifts, _)) if matches!(cli.command, Command::Check { .. }) && !drifts.is_empty() => {
            for drift in &drifts {
                eprintln!("{drift}");
            }
            eprintln!("run `velnor-gen generate` to update the generated files");
            Exit::from(1)
        }
        Ok((drifts, identity)) => {
            if drifts.is_empty() {
                println!("generated files are up to date");
            }
            for drift in &drifts {
                match drift {
                    Drift::Changed(path) | Drift::Missing(path) => println!("wrote {path}"),
                    Drift::Stale(path) => println!("removed {path}"),
                    Drift::Foreign(path) | Drift::Unmarked(path) => println!("kept {path}"),
                }
            }
            if let Some(identity) = identity {
                print!("{}", identity.lines());
            }
            Exit::SUCCESS
        }
        Err(error) => {
            eprintln!("velnor-gen: {error}");
            Exit::from(2)
        }
    }
}

fn suggest(path: &Path) -> Exit {
    let result = toplevel(path)
        .and_then(|root| read_view(&root, false, None))
        .and_then(|(view, _)| crate::suggest_groups(&view).map_err(Error::Generate));
    match result {
        Ok((text, notes)) => {
            for note in notes {
                eprintln!("velnor-gen: {note}");
            }
            if text.is_empty() {
                eprintln!(
                    "velnor-gen: no test binary takes more than a third of its root's test time"
                );
            } else {
                print!("{text}");
            }
            Exit::SUCCESS
        }
        Err(error) => {
            eprintln!("velnor-gen: {error}");
            Exit::from(2)
        }
    }
}

fn policy_view(view: &RepoView, expected: &BTreeMap<RepoPath, String>) -> RepoView {
    let mut view = view.clone();
    for (path, content) in expected {
        let name = path.as_str();
        let generated = name.strip_prefix(".github/workflows/").is_some_and(|file| {
            std::path::Path::new(file).extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml")
            })
        });
        if generated {
            view.files.insert(path.clone(), content.as_bytes().to_vec());
        }
    }
    view
}

fn execute(cli: &Cli) -> Result<(Vec<Drift>, Option<JobAuthorityIdentity>), Error> {
    let root = toplevel(&cli.root)?;
    if let Command::Check { verify_release } = &cli.command {
        check_lock(&root, *verify_release)?;
    }
    let mut wanted = workflow_paths(&root)?;
    wanted.push(METADATA_PATH);
    wanted.push(JOB_AUTHORITY_INVENTORY_PATH);
    let mut workflows = read_files(&root, &wanted)?;
    let engine_configured = regular_file(&root, &ENGINE_CONFIG)?.is_some();
    let view = read_view(&root, false, None)?.0;
    if let Ok(Some(listed)) = job_authority_workflows(&view) {
        stored_bytes(&root, &mut workflows, &listed)?;
    }
    let (expected, drifts) =
        plan_generate(&view, &workflows, engine_configured, &mut std::io::stderr())
            .map_err(Error::Generate)?;
    policy::check(&root, &policy_view(&view, &expected))?;
    if cli.command == Command::Generate {
        for note in notes(&view).map_err(Error::Generate)? {
            eprintln!("velnor-gen: note: {note}");
        }
        if let Some(note) =
            crate::sparse_note(&view, &tracked_sizes(&root, &view)).map_err(Error::Generate)?
        {
            eprintln!("velnor-gen: note: {note}");
        }
    }
    if let Some(Drift::Foreign(path)) = drifts.iter().find(|d| matches!(d, Drift::Foreign(_))) {
        return Err(Error::Foreign(path.clone()));
    }
    let identity = if cli.command == Command::Generate {
        let identity = with_running(|running| job_authority_identity(&view, running))?
            .map_err(Error::Generate)?;
        apply(&root, &expected, &drifts)?;
        identity
    } else {
        None
    };
    Ok((drifts, identity))
}

pub fn apply(
    root: &Path,
    expected: &BTreeMap<RepoPath, String>,
    drifts: &[Drift],
) -> Result<(), Error> {
    for change in drifts {
        let path = change.path();
        let existing = regular_file(root, path)?;
        match (change, expected.get(path), existing) {
            (Drift::Foreign(_), _, _) => return Err(Error::Foreign(path.clone())),
            (Drift::Unmarked(_), _, _) | (_, None, None) => {}
            (_, Some(content), _) => replace(&root.join(path.as_str()), content.as_bytes())?,
            (_, None, Some(file)) => {
                fs::remove_file(&file).map_err(|e| Error::File(file.clone(), e))?;
            }
        }
    }
    Ok(())
}

fn temporary_path(file: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(file.file_name().unwrap_or_default());
    name.push(".velnor-gen");
    file.with_file_name(name)
}

fn stage(file: &Path, content: &[u8]) -> Result<PathBuf, Error> {
    let parent = file
        .parent()
        .ok_or_else(|| Error::File(file.into(), ErrorKind::InvalidInput.into()))?;
    fs::create_dir_all(parent).map_err(|e| Error::File(parent.into(), e))?;
    let temporary = temporary_path(file);
    match fs::remove_file(&temporary) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(Error::File(temporary, error));
        }
        _ => {}
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut handle| handle.write_all(content))
        .map_err(|e| {
            fs::remove_file(&temporary).ok();
            Error::File(temporary.clone(), e)
        })?;
    Ok(temporary)
}

fn replace(file: &Path, content: &[u8]) -> Result<(), Error> {
    let temporary = stage(file, content)?;
    fs::rename(&temporary, file).map_err(|e| Error::File(file.into(), e))
}

pub fn manifest_file(root: &Path, manifest: &RepoPath) -> Result<PathBuf, Error> {
    regular_file(
        root,
        &manifest.sibling(&RepoPath::from_static("Cargo.lock")),
    )?;
    regular_file(root, manifest)?.ok_or_else(|| Error::NotRegular(manifest.clone()))
}

fn toplevel(path: &Path) -> Result<PathBuf, Error> {
    let output = program(
        path,
        "git",
        &[OsStr::new("rev-parse"), OsStr::new("--show-toplevel")],
    )?;
    let text = String::from_utf8(output)
        .map_err(|_| Error::Repository("the repository path is not UTF-8".to_owned()))?;
    let root = PathBuf::from(text.trim_end_matches('\n'));
    fs::canonicalize(&root).map_err(|e| Error::File(root, e))
}

#[derive(Debug)]
pub struct Checkout {
    pub root: PathBuf,
    pub view: RepoView,
}

pub fn read_checkout(path: &Path) -> Result<Checkout, Error> {
    read_checkout_under(path, None)
}

pub fn read_checkout_under(path: &Path, cargo: Option<&Cargo<'_>>) -> Result<Checkout, Error> {
    let root = toplevel(path)?;
    let view = read_view(&root, false, cargo)?.0;
    Ok(Checkout { root, view })
}

fn program(directory: &Path, name: &str, args: &[&OsStr]) -> Result<Vec<u8>, Error> {
    run(
        Process::new(name).args(args).current_dir(directory),
        name,
        args,
    )
}

/// Runs a program that evaluates the checkout's mise config (the mise `cargo`
/// wrapper). mise refuses a config it does not trust, so the child also gets
/// `root` appended to `MISE_TRUSTED_CONFIG_PATHS`. Only this child sees the
/// value; the repository it trusts is the one velnor-gen was pointed at.
fn program_trusting(
    directory: &Path,
    root: &Path,
    name: &str,
    args: &[&OsStr],
) -> Result<Vec<u8>, Error> {
    if root.as_os_str().as_encoded_bytes().contains(&b':') {
        return Err(Error::Repository(format!(
            "{} contains ':', so it cannot be added to MISE_TRUSTED_CONFIG_PATHS",
            root.display()
        )));
    }
    let mut trusted = std::env::var_os("MISE_TRUSTED_CONFIG_PATHS").unwrap_or_default();
    if !trusted.is_empty() {
        trusted.push(":");
    }
    trusted.push(root);
    run(
        Process::new(name)
            .args(args)
            .current_dir(directory)
            .env("MISE_TRUSTED_CONFIG_PATHS", trusted),
        name,
        args,
    )
}

fn run(command: &mut Process, name: &str, args: &[&OsStr]) -> Result<Vec<u8>, Error> {
    let label = format!("{name} {}", args[0].display());
    let output = command
        .output()
        .map_err(|error| Error::Program(label.clone(), error.to_string()))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(Error::Program(
            label,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    }
}
