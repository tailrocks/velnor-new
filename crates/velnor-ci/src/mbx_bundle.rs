// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use crate::error::CiError;
use crate::mbx_store::{self, SEED_DIR_ENV, SHARED_DIR_ENV, random_u64};
use crate::tools_local::valid_key;

pub const BUNDLES_DIR: &str = "mbx-bundles";
pub const GROUP_ENV: &str = "MBX_CACHE_EXPORT_GROUP";
const STALE_TEMP: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Verb {
    Start,
    Finish,
}

#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    pub verb: Verb,
    pub event_name: &'a str,
    pub git_ref: &'a str,
    pub ref_protected: bool,
    pub default_branch: Option<&'a str>,
    pub shared_dir: Option<&'a str>,
    pub seed_dir: Option<&'a str>,
    pub job: &'a str,
    pub cache_dir: Option<&'a Path>,
    pub runner_temp: Option<&'a Path>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Skip(&'static str),
    Group { key: String },
    Import { archive: PathBuf },
    Export { dir: PathBuf, key: String },
}

#[must_use]
pub fn group_key(job: &str) -> Option<String> {
    let key: String = job
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(200)
        .collect();
    valid_key(&key).then_some(key)
}

#[must_use]
pub fn plan(inputs: &Inputs<'_>) -> Plan {
    let Some(key) = group_key(inputs.job) else {
        return Plan::Skip("GITHUB_JOB is not a plain job name");
    };
    let store = mbx_store::select(&mbx_store::Inputs {
        event_name: inputs.event_name,
        git_ref: inputs.git_ref,
        ref_protected: inputs.ref_protected,
        default_branch: inputs.default_branch,
        shared_dir: inputs.shared_dir,
    });
    match store {
        mbx_store::Outcome::Shared { dir } => {
            if inputs.cache_dir != Some(dir.as_path()) {
                return Plan::Skip("MBX_CACHE_DIR is not the shared store");
            }
            match inputs.verb {
                Verb::Start => Plan::Group { key },
                Verb::Finish => Plan::Export { dir, key },
            }
        }
        mbx_store::Outcome::Rejected(_) | mbx_store::Outcome::NotOffered => {
            Plan::Skip("no shared store on this runner")
        }
        mbx_store::Outcome::Untrusted => match inputs.verb {
            Verb::Finish => Plan::Skip("an untrusted event never writes a bundle"),
            Verb::Start => import_plan(inputs, &key),
        },
    }
}

fn import_plan(inputs: &Inputs<'_>, key: &str) -> Plan {
    let Some(seed) = inputs.seed_dir.filter(|dir| !dir.is_empty()) else {
        return Plan::Skip("no trusted store is offered");
    };
    let Some(cache_dir) = inputs.cache_dir else {
        return Plan::Skip("MBX_CACHE_DIR is not set");
    };
    let private = inputs
        .runner_temp
        .is_some_and(|temp| temp.is_absolute() && cache_dir.starts_with(temp));
    if !private {
        return Plan::Skip("MBX_CACHE_DIR is not a private store under RUNNER_TEMP");
    }
    match seed_archive(Path::new(seed), key) {
        Ok(archive) => Plan::Import { archive },
        Err(reason) => Plan::Skip(reason),
    }
}

fn seed_archive(seed: &Path, key: &str) -> Result<PathBuf, &'static str> {
    if !seed.is_absolute()
        || seed
            .components()
            .any(|part| !matches!(part, Component::RootDir | Component::Normal(_)))
    {
        return Err("the trusted store path is not a normal absolute path");
    }
    let archive = seed.join(BUNDLES_DIR).join(format!("{key}.tar"));
    let metadata = fs::symlink_metadata(&archive).map_err(|_| "the trusted store has no bundle")?;
    if !metadata.is_file() {
        return Err("the bundle is not a regular file");
    }
    if fs::canonicalize(&archive).map_err(|_| "the bundle is unreadable")? != archive {
        return Err("the bundle path contains a symlink");
    }
    Ok(archive)
}

fn mbx(program: &OsStr, args: &[&OsStr]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cannot start mbx: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    let line = text.lines().rev().find(|line| !line.trim().is_empty());
    Err(format!(
        "mbx {}: {}",
        output.status,
        line.unwrap_or("no message")
    ))
}

fn remove_stale_temps(dir: &Path, key: &str) {
    let prefix = format!(".{key}.");
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| SystemTime::now().duration_since(time).ok())
            .is_some_and(|age| age > STALE_TEMP);
        if name.starts_with(&prefix) && name.ends_with(".tmp") && old {
            fs::remove_file(entry.path()).ok();
        }
    }
}

fn export(mbx_program: &OsStr, shared: &Path, key: &str) -> Result<PathBuf, String> {
    let dir = shared.join(BUNDLES_DIR);
    fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    remove_stale_temps(&dir, key);
    let temp = dir.join(format!(".{key}.{:016x}.tmp", random_u64()));
    let target = dir.join(format!("{key}.tar"));
    let result = mbx(
        mbx_program,
        &[
            OsStr::new("cache"),
            OsStr::new("export"),
            OsStr::new("--group"),
            OsStr::new(key),
            OsStr::new("--format"),
            OsStr::new("tar"),
            temp.as_os_str(),
        ],
    )
    .and_then(|()| {
        fs::rename(&temp, &target).map_err(|error| format!("cannot publish the bundle: {error}"))
    });
    if result.is_err() {
        fs::remove_file(&temp).ok();
    }
    result.map(|()| target)
}

fn append_env(line: &str) -> Result<(), CiError> {
    let file = std::env::var("GITHUB_ENV").map_err(|_| CiError::new("set GITHUB_ENV"))?;
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&file)
        .and_then(|mut handle| handle.write_all(line.as_bytes()))
        .map_err(|error| CiError::new(format!("cannot write {file}: {error}")))
}

pub fn apply(
    plan: &Plan,
    mbx_program: &OsStr,
    append: impl FnOnce(&str) -> Result<(), CiError>,
) -> Result<String, CiError> {
    Ok(match plan {
        Plan::Skip(reason) => format!("velnor: no MBX bundle ({reason})\n"),
        Plan::Group { key } => {
            append(&format!("{GROUP_ENV}={key}\n"))?;
            format!("velnor: MBX builds of this job are exported as bundle {key}\n")
        }
        Plan::Import { archive } => match mbx(
            mbx_program,
            &[
                OsStr::new("cache"),
                OsStr::new("import"),
                archive.as_os_str(),
            ],
        ) {
            Ok(()) => format!("velnor: MBX imported the bundle {}\n", archive.display()),
            Err(reason) => {
                format!("::warning::MBX bundle not imported ({reason}); MBX builds cold\n")
            }
        },
        Plan::Export { dir, key } => match export(mbx_program, dir, key) {
            Ok(target) => format!("velnor: MBX exported the bundle {}\n", target.display()),
            Err(reason) => format!("::warning::MBX bundle not exported ({reason})\n"),
        },
    })
}

pub fn setup(verb: Verb) -> Result<String, CiError> {
    let var = |name: &str| std::env::var(name).ok();
    let default_branch = mbx_store::default_branch();
    let cache_dir = var("MBX_CACHE_DIR").map(PathBuf::from);
    let runner_temp = var("RUNNER_TEMP").map(PathBuf::from);
    let (shared, seed) = (var(SHARED_DIR_ENV), var(SEED_DIR_ENV));
    let plan = plan(&Inputs {
        verb,
        event_name: &var("GITHUB_EVENT_NAME").unwrap_or_default(),
        git_ref: &var("GITHUB_REF").unwrap_or_default(),
        ref_protected: var("GITHUB_REF_PROTECTED").as_deref() == Some("true"),
        default_branch: default_branch.as_deref(),
        shared_dir: shared.as_deref(),
        seed_dir: seed.as_deref(),
        job: &var("GITHUB_JOB").unwrap_or_default(),
        cache_dir: cache_dir.as_deref(),
        runner_temp: runner_temp.as_deref(),
    });
    apply(&plan, OsStr::new("mbx"), append_env)
}
