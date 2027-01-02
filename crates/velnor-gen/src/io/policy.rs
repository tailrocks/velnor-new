// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_model::{RepoPath, RepoView, RustCiConfig};
use velnor_render::{env_get, is_rustc_wrapper_key, is_sccache_program, truthy_value};

use files::{
    check_cargo_config, check_hk_pkl, check_mise_config, check_oxlint_parity, check_package_json,
};
use workflow::check_workflow;

use super::{Error, read_files};

const MISE_TOOL_MBX: &str = "mr-boxington";
const MISE_TOOLS: &[(&str, &str)] = &[("tsrs", "7.1.2"), ("oxlint-tsgolint", "7.1.2000")];
const DEFAULT_OXLINT_THREADS: u16 = 4;

fn refuse(message: String) -> Error {
    Error::Repository(message)
}

fn is_cargo_config(path: &str) -> bool {
    path == ".cargo/config.toml"
        || path == ".cargo/config"
        || path.ends_with("/.cargo/config.toml")
        || path.ends_with("/.cargo/config")
}

fn is_mise_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == "mise.toml" || name == ".mise.toml" || name == "mise.local.toml"
}

fn is_workflow(path: &str) -> bool {
    path.strip_prefix(".github/workflows/").is_some_and(|name| {
        Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
    })
}

fn is_package_json(path: &str) -> bool {
    path.rsplit('/').next() == Some("package.json")
}

fn is_stale_prettier_config(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == ".prettierrc"
        || name.starts_with(".prettierrc.")
        || name == ".prettierignore"
        || name.starts_with("prettier.config.")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn oxlint_threads(view: &RepoView) -> u16 {
    let Some(bytes) = view.files.get(&velnor_rust::CONFIG_PATH) else {
        return DEFAULT_OXLINT_THREADS;
    };
    let Ok(table) = toml::from_str::<toml::Table>(&text(bytes)) else {
        return DEFAULT_OXLINT_THREADS;
    };
    table
        .get("bun")
        .and_then(toml::Value::as_table)
        .and_then(|bun| bun.get("oxlint_threads"))
        .and_then(toml::Value::as_integer)
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| (1..=64).contains(value))
        .unwrap_or(DEFAULT_OXLINT_THREADS)
}

fn check_env_entries(
    context: &str,
    env: &[(String, String)],
    oxlint_threads: u16,
) -> Result<(), Error> {
    if env
        .iter()
        .any(|(key, value)| is_rustc_wrapper_key(key) && is_sccache_program(value))
    {
        return Err(refuse(format!(
            "{context} sets RUSTC_WRAPPER=sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
        )));
    }
    for (key, value) in env {
        if key.eq_ignore_ascii_case("MBX_LINKER_DEFAULT") {
            return Err(refuse(format!(
                "{context} sets MBX_LINKER_DEFAULT; mbx 2.7.1 ignores it, use MBX_LINKER"
            )));
        }
        if key.eq_ignore_ascii_case("MBX_LINKER") && RustCiConfig::parse_linker(value).is_none() {
            return Err(refuse(format!(
                "{context} sets MBX_LINKER={value:?}; {}",
                RustCiConfig::LINKER_SYNTAX
            )));
        }
        if (key.eq_ignore_ascii_case("TSRS_FAST") || key.eq_ignore_ascii_case("OXLINT_TSRS_FAST"))
            && truthy_value(value)
        {
            return Err(refuse(format!(
                "{context} sets {key}={value:?}; TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481)"
            )));
        }
        if key.eq_ignore_ascii_case("OXLINT_THREADS")
            || key.eq_ignore_ascii_case("RAYON_NUM_THREADS")
        {
            if value.contains("${{") {
                continue;
            }
            let Ok(threads) = value.trim().parse::<u16>() else {
                return Err(refuse(format!(
                    "{context} sets {key}={value:?}; the thread cap must be an integer between 1 and 64"
                )));
            };
            let within_cap = if key.eq_ignore_ascii_case("RAYON_NUM_THREADS") {
                threads == 4 || threads <= oxlint_threads
            } else {
                threads <= oxlint_threads
            };
            if !(1..=64).contains(&threads) || !within_cap {
                return Err(refuse(format!(
                    "{context} sets {key}={threads}; the thread cap must be between 1 and the configured oxlint_threads of {oxlint_threads}"
                )));
            }
        }
    }
    Ok(())
}

fn expected_oxc_env(oxlint_threads: u16) -> Vec<(&'static str, String)> {
    vec![
        ("TSRS_FAST", "0".to_owned()),
        ("OXLINT_THREADS", oxlint_threads.to_string()),
        ("RAYON_NUM_THREADS", "4".to_owned()),
    ]
}

fn check_oxc_env(
    context: &str,
    env: &[(String, String)],
    oxlint_threads: u16,
) -> Result<(), Error> {
    for (key, expected) in expected_oxc_env(oxlint_threads) {
        if env_get(env, key) != Some(expected.as_str()) {
            return Err(refuse(format!(
                "{context} runs oxlint/tsrs without {key}={expected}; a blocking CI gate exports TSRS_FAST=0, OXLINT_THREADS={oxlint_threads} and RAYON_NUM_THREADS=4"
            )));
        }
    }
    Ok(())
}

pub fn check(root: &Path, view: &RepoView) -> Result<(), Error> {
    let tracked: Vec<RepoPath> = view.tracked_paths.iter().cloned().collect();
    let stale: Vec<&RepoPath> = tracked
        .iter()
        .filter(|path| is_stale_prettier_config(path.as_str()))
        .collect();
    if let Some(path) = stale.first() {
        return Err(refuse(format!(
            "{path} is a stale prettier config; the formatter is oxfmt (remove the file and pin `oxfmt` in mise.toml)"
        )));
    }
    let extra: Vec<RepoPath> = tracked
        .iter()
        .filter(|path| is_package_json(path.as_str()) || path.as_str() == "hk.pkl")
        .cloned()
        .collect();
    let extras = read_files(root, &extra)?;
    let threads = oxlint_threads(view);
    for (path, bytes) in &view.files {
        let name = path.as_str();
        if is_cargo_config(name) {
            check_cargo_config(path, &text(bytes))?;
        }
        if is_mise_config(name) {
            check_mise_config(path, bytes, threads)?;
        }
        if is_workflow(name) {
            check_workflow(path, &text(bytes), threads)?;
        }
    }
    let packages: Vec<(&RepoPath, &Vec<u8>)> = extras
        .iter()
        .filter(|(path, _)| is_package_json(path.as_str()))
        .collect();
    for (path, bytes) in &packages {
        check_package_json(path, &text(bytes))?;
    }
    if let Some(bytes) = extras.get(&RepoPath::from_static("hk.pkl")) {
        check_hk_pkl(&text(bytes))?;
    }
    check_oxlint_parity(view, &packages)
}

mod files;
mod workflow;
