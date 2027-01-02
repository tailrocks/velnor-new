// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Repository policy guards run by `velnor-gen check` and `velnor-gen generate`:
//! banned `sccache` wrappers, the `mbx >= 2.7.0` floor, Oxc soundness defaults
//! (`TSRS_FAST=0`, thread caps, `oxfmt`), version floors and `gitleaks`
//! `--ignore-gitleaks-allow`. They read the tracked files of the checkout, not
//! only the generated workflow.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;
use velnor_model::{RepoPath, RepoView, RustCiConfig};

use super::{Error, read_files};

const MISE_TOOL_MBX: &str = "mr-boxington";
const MISE_TOOLS: &[(&str, &str)] = &[("tsrs", "7.1.2"), ("oxlint-tsgolint", "7.1.2000")];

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

/// One message per violated policy, in a stable order.
pub(crate) fn check(root: &Path, view: &RepoView) -> Result<(), Error> {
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
    for (path, bytes) in &view.files {
        let name = path.as_str();
        if is_cargo_config(name) {
            check_cargo_config(path, &text(bytes))?;
        }
        if is_mise_config(name) {
            check_mise_config(path, bytes)?;
        }
        if is_workflow(name) {
            check_workflow(path, &text(bytes))?;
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

fn check_cargo_config(path: &RepoPath, content: &str) -> Result<(), Error> {
    let Ok(table) = toml::from_str::<toml::Table>(content) else {
        if content.to_ascii_lowercase().contains("sccache") {
            return Err(refuse(format!(
                "{path} names sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
        return Ok(());
    };
    let wrapper = |key: &str| -> Option<String> {
        let from_build = table
            .get("build")
            .and_then(toml::Value::as_table)
            .and_then(|build| build.get(key))
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let from_env = table
            .get("env")
            .and_then(toml::Value::as_table)
            .and_then(|env| env.get(&env_key(key)))
            .and_then(|entry| match entry {
                toml::Value::String(value) => Some(value.clone()),
                toml::Value::Table(table) => table
                    .get("value")
                    .and_then(toml::Value::as_str)
                    .map(str::to_owned),
                _ => None,
            });
        from_build.or(from_env)
    };
    for key in ["rustc-wrapper", "rustc-workspace-wrapper"] {
        if let Some(value) = wrapper(key)
            && is_sccache(&value)
        {
            return Err(refuse(format!(
                "{path} sets `{key} = {value:?}`; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
            )));
        }
    }
    if content.to_ascii_lowercase().contains("sccache") {
        return Err(refuse(format!(
            "{path} names sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache"
        )));
    }
    Ok(())
}

fn env_key(key: &str) -> String {
    key.replace('-', "_").to_ascii_uppercase()
}

fn is_sccache(value: &str) -> bool {
    value
        .split_whitespace()
        .next()
        .and_then(|program| program.rsplit('/').next())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("sccache") || name.eq_ignore_ascii_case("sccache.exe")
        })
}

fn check_mise_config(path: &RepoPath, bytes: &[u8]) -> Result<(), Error> {
    if let Ok(Some(requests)) = velnor_rust::tool_requests(bytes, MISE_TOOL_MBX) {
        for request in &requests {
            if !RustCiConfig::mbx_version_supported(&request.version) {
                return Err(refuse(format!(
                    "{path} pins {MISE_TOOL_MBX} {}; velnor-gen requires >= 2.7.0 (GHSA-wv47-h4rq-3qh3 and #1417; target 2.7.1)",
                    request.version
                )));
            }
        }
    }
    for (tool, floor) in MISE_TOOLS {
        if let Ok(Some(requests)) = velnor_rust::tool_requests(bytes, tool) {
            for request in &requests {
                let supported = match *tool {
                    "tsrs" => RustCiConfig::tsrs_version_supported(&request.version),
                    _ => RustCiConfig::oxlint_tsgolint_version_supported(&request.version),
                };
                if !supported {
                    return Err(refuse(format!(
                        "{path} pins {tool} {}; velnor-gen requires >= {floor} on CI gates",
                        request.version
                    )));
                }
            }
        }
    }
    if let Ok(table) = toml::from_str::<toml::Table>(&text(bytes))
        && let Some(env) = table.get("env").and_then(toml::Value::as_table)
    {
        for key in ["TSRS_FAST", "OXLINT_TSRS_FAST"] {
            if let Some(value) = env.get(key).and_then(toml::Value::as_str)
                && is_truthy(value)
            {
                return Err(refuse(format!(
                    "{path} sets {key}={value:?}; TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481)"
                )));
            }
        }
        if env.contains_key("MBX_LINKER_DEFAULT") {
            return Err(refuse(format!(
                "{path} sets MBX_LINKER_DEFAULT; mbx 2.7.1 ignores it, use MBX_LINKER (or linker = \"mold\"/\"wild\" in .velnor/rust-ci.toml)"
            )));
        }
    }
    Ok(())
}

fn is_truthy(value: &str) -> bool {
    matches!(value.trim(), "1" | "true" | "yes" | "on")
}

fn check_package_json(path: &RepoPath, content: &str) -> Result<(), Error> {
    let Ok(document) = serde_json::from_str::<Value>(content) else {
        return Ok(());
    };
    for section in ["dependencies", "devDependencies", "optionalDependencies"] {
        if let Some(entries) = document.get(section).and_then(Value::as_object)
            && (entries.contains_key("prettier")
                || entries.contains_key("prettier-plugin-tailwindcss"))
        {
            return Err(refuse(format!(
                "{path} depends on prettier; the formatter is oxfmt (remove prettier and pin oxfmt)"
            )));
        }
    }
    if let Some(scripts) = document.get("scripts").and_then(Value::as_object) {
        for (name, command) in scripts {
            if command
                .as_str()
                .is_some_and(|command| mentions_word(command, "prettier"))
            {
                return Err(refuse(format!(
                    "{path} script {name:?} runs prettier; the formatter is oxfmt"
                )));
            }
        }
    }
    Ok(())
}

fn check_hk_pkl(content: &str) -> Result<(), Error> {
    if mentions_prettier(content) {
        return Err(refuse(
            "hk.pkl runs prettier; the formatter is oxfmt".to_owned(),
        ));
    }
    for (number, line) in content.lines().enumerate() {
        if gitleaks_scan(line)
            && (!line.contains("--ignore-gitleaks-allow") || diff_only_gitleaks(line))
        {
            return Err(refuse(format!(
                "hk.pkl:{} runs gitleaks without --ignore-gitleaks-allow or as a diff-only scan",
                number + 1
            )));
        }
    }
    if content.contains("TSRS_FAST")
        && content.lines().any(|line| {
            line.contains("TSRS_FAST")
                && line
                    .split_once('=')
                    .is_some_and(|(_, value)| is_truthy(value.trim().trim_matches('"')))
        })
    {
        return Err(refuse(
            "hk.pkl sets TSRS_FAST=1; TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481)"
                .to_owned(),
        ));
    }
    Ok(())
}

fn mentions_word(command: &str, word: &str) -> bool {
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.')))
        .any(|token| {
            token == word
                || token
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| name == word || name.starts_with(&format!("{word}-")))
        })
}

fn mentions_prettier(content: &str) -> bool {
    content.lines().any(|line| mentions_word(line, "prettier"))
}

fn check_oxlint_parity(view: &RepoView, packages: &[(&RepoPath, &Vec<u8>)]) -> Result<(), Error> {
    let mut mise_versions: BTreeSet<String> = BTreeSet::new();
    for (path, bytes) in &view.files {
        if is_mise_config(path.as_str())
            && let Ok(Some(requests)) = velnor_rust::tool_requests(bytes, "oxlint")
        {
            for request in requests {
                mise_versions.insert(normalize_version(&request.version));
            }
        }
    }
    if mise_versions.is_empty() {
        return Ok(());
    }
    for (path, bytes) in packages {
        let Ok(document) = serde_json::from_str::<Value>(&text(bytes)) else {
            continue;
        };
        for section in ["dependencies", "devDependencies", "optionalDependencies"] {
            let Some(version) = document
                .get(section)
                .and_then(Value::as_object)
                .and_then(|entries| entries.get("oxlint"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let package_version = normalize_version(version);
            if !mise_versions.contains(&package_version) {
                let mise_list: Vec<&str> = mise_versions.iter().map(String::as_str).collect();
                return Err(refuse(format!(
                    "{path} pins oxlint {version} while mise.toml pins oxlint {}; keep one oxlint version in both",
                    mise_list.join(", ")
                )));
            }
        }
    }
    Ok(())
}

fn normalize_version(version: &str) -> String {
    version
        .trim()
        .trim_start_matches(['^', '~', '=', '>', '<', 'v'])
        .to_owned()
}

fn check_workflow(path: &RepoPath, content: &str) -> Result<(), Error> {
    check_workflow_text(path, content)?;
    let Some(document) = crate::workflow_triggers::parse_workflow(content) else {
        return Ok(());
    };
    check_workflow_jobs(path, &document)
}

fn check_workflow_text(path: &RepoPath, content: &str) -> Result<(), Error> {
    for (number, line) in content.lines().enumerate() {
        let code = line.split('#').next().unwrap_or_default();
        if code.contains("RUSTC_WRAPPER") && code.to_ascii_lowercase().contains("sccache") {
            return Err(refuse(format!(
                "{path}:{} sets RUSTC_WRAPPER=sccache; RUSTC_WRAPPER=sccache is forbidden because mbx defers to an external wrapper and bypasses its cache",
                number + 1
            )));
        }
        if code.contains("MBX_LINKER_DEFAULT") && !code.trim_start().starts_with('#') {
            return Err(refuse(format!(
                "{path}:{} sets MBX_LINKER_DEFAULT; mbx 2.7.1 ignores it, use MBX_LINKER",
                number + 1
            )));
        }
        if code.contains("TSRS_FAST") && line_sets_truthy(code, "TSRS_FAST") {
            return Err(refuse(format!(
                "{path}:{} sets TSRS_FAST=1; a blocking CI gate exports TSRS_FAST=0 (oxc-project/tsrs#1481)",
                number + 1
            )));
        }
        if mentions_word(code, "prettier")
            && !code.trim_start().starts_with("name:")
            && !code.trim_start().starts_with('#')
        {
            return Err(refuse(format!(
                "{path}:{} runs prettier; the formatter is oxfmt",
                number + 1
            )));
        }
    }
    Ok(())
}

fn line_sets_truthy(line: &str, key: &str) -> bool {
    let Some((_, rest)) = line.split_once(key) else {
        return false;
    };
    let value = rest
        .trim_start_matches([' ', ':', '=', '"', '\''])
        .split([' ', '"', '\'', ',', '}'])
        .next()
        .unwrap_or_default();
    is_truthy(value)
}

fn check_workflow_jobs(path: &RepoPath, document: &Value) -> Result<(), Error> {
    let workflow_env = document.get("env");
    let Some(jobs) = document.get("jobs").and_then(Value::as_object) else {
        return Ok(());
    };
    for (job_id, job) in jobs {
        let job_env = job.get("env");
        let mut commands = Vec::new();
        for step in job
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(run) = step.get("run").and_then(Value::as_str) {
                commands.push(run);
            }
        }
        for command in &commands {
            if gitleaks_scan(command)
                && (!command.contains("--ignore-gitleaks-allow") || diff_only_gitleaks(command))
            {
                return Err(refuse(format!(
                    "{path} job {job_id}: a gitleaks scan must scan the tree with --ignore-gitleaks-allow, not a diff-only scan"
                )));
            }
            if mentions_word(command, "tsrs")
                || mentions_word(command, "oxlint")
                || mentions_word(command, "oxlint-tsgolint")
            {
                for (key, expected) in [
                    ("TSRS_FAST", "0"),
                    ("OXLINT_THREADS", "4"),
                    ("RAYON_NUM_THREADS", "4"),
                ] {
                    let value = env_value(job_env, key).or_else(|| env_value(workflow_env, key));
                    if value.as_deref() != Some(expected) {
                        return Err(refuse(format!(
                            "{path} job {job_id} runs oxlint/tsrs without {key}={expected}; a blocking CI gate exports TSRS_FAST=0, OXLINT_THREADS=4 and RAYON_NUM_THREADS=4"
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

/// True when a gitleaks command asks for a diff-only scan (`--diff`, `--staged`,
/// `--pre-commit`); `--diff-merges` is a git log option and does not count.
fn diff_only_gitleaks(command: &str) -> bool {
    command.split_whitespace().any(|token| {
        let token = token.trim_matches(|c| c == '"' || c == '\'');
        token == "--diff"
            || token == "--staged"
            || token == "--pre-commit"
            || token.starts_with("--diff=")
    })
}

/// True when a command actually runs a gitleaks scan, not `gitleaks version`.
fn gitleaks_scan(command: &str) -> bool {
    let mut tokens = command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/' | '.' | '=')))
        .filter(|token| !token.is_empty());
    while let Some(token) = tokens.next() {
        if token == "gitleaks" || token.ends_with("/gitleaks") {
            return tokens.next().is_some_and(|next| {
                matches!(next, "git" | "dir" | "detect" | "protect" | "stdin")
            });
        }
    }
    false
}

fn env_value(env: Option<&Value>, key: &str) -> Option<String> {
    let entries = env?.as_object()?;
    let entry = entries.get(key)?;
    match entry {
        Value::String(value) => Some(value.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(text: &str) -> RepoPath {
        RepoPath::new(text).unwrap_or_else(|error| unreachable!("{error}"))
    }

    fn message(result: Result<(), Error>) -> Option<String> {
        result.err().map(|error| error.to_string())
    }

    #[test]
    fn sccache_cargo_configs_are_refused_in_every_spelling() {
        for config in [
            "[build]\nrustc-wrapper = \"sccache\"\n",
            "[build]\nrustc-workspace-wrapper = \"/usr/bin/sccache\"\n",
            "[env]\nRUSTC_WRAPPER = \"sccache\"\n",
            "[env]\nRUSTC_WRAPPER = { value = \"sccache\", relative = true }\n",
        ] {
            let found = message(check_cargo_config(&path(".cargo/config.toml"), config));
            assert!(found.is_some(), "{config}");
            assert!(found.unwrap_or_default().contains("sccache"), "{config}");
        }
        assert!(
            message(check_cargo_config(
                &path(".cargo/config.toml"),
                "[build]\njobs = 8\n"
            ))
            .is_none()
        );
    }

    #[test]
    fn mbx_below_the_floor_and_old_tsrs_pins_are_refused() {
        let old = b"[tools]\nmr-boxington = \"2.5.1\"\n";
        assert!(message(check_mise_config(&path("mise.toml"), old)).is_some());
        let current = b"[tools]\nmr-boxington = \"v2.7.1\"\n";
        assert!(message(check_mise_config(&path("mise.toml"), current)).is_none());
        let tsrs_old = b"[tools]\ntsrs = \"7.1.1\"\n";
        assert!(message(check_mise_config(&path("mise.toml"), tsrs_old)).is_some());
        let tsrs_ok = b"[tools]\ntsrs = \"7.1.2\"\n\"oxlint-tsgolint\" = \"7.1.2000\"\n";
        assert!(message(check_mise_config(&path("mise.toml"), tsrs_ok)).is_none());
    }

    #[test]
    fn tsrs_fast_one_and_prettier_in_workflows_are_refused() {
        let fast = "jobs:\n  lint:\n    env:\n      TSRS_FAST: \"1\"\n    steps:\n      - run: bunx tsrs lint\n";
        assert!(message(check_workflow_text(&path(".github/workflows/ci.yml"), fast)).is_some());
        let pretty = "jobs:\n  fmt:\n    steps:\n      - run: bunx prettier --check .\n";
        assert!(
            message(check_workflow_text(
                &path(".github/workflows/ci.yml"),
                pretty
            ))
            .is_some()
        );
        let sccache = "jobs:\n  test:\n    env:\n      RUSTC_WRAPPER: sccache\n    steps:\n      - run: cargo test\n";
        assert!(
            message(check_workflow_text(
                &path(".github/workflows/ci.yml"),
                sccache
            ))
            .is_some()
        );
    }

    #[test]
    fn oxlint_jobs_need_soundness_env_and_gitleaks_needs_ignore_allow() {
        let document: Value = serde_json::from_str(
            r#"{"jobs":{"lint":{"steps":[{"run":"bunx oxlint --threads=4 ."}]}}}"#,
        )
        .unwrap_or(Value::Null);
        assert!(
            message(check_workflow_jobs(
                &path(".github/workflows/ci.yml"),
                &document
            ))
            .is_some()
        );
        let good: Value = serde_json::from_str(
            r#"{"jobs":{"lint":{"env":{"TSRS_FAST":"0","OXLINT_THREADS":"4","RAYON_NUM_THREADS":"4"},"steps":[{"run":"bunx oxlint --threads=4 ."}]}}}"#,
        ).unwrap_or(Value::Null);
        assert!(
            message(check_workflow_jobs(
                &path(".github/workflows/ci.yml"),
                &good
            ))
            .is_none()
        );
        let diff_gitleaks: Value = serde_json::from_str(
            r#"{"jobs":{"scan":{"steps":[{"run":"gitleaks git --diff HEAD~1 --ignore-gitleaks-allow"}]}}}"#,
        ).unwrap_or(Value::Null);
        assert!(
            message(check_workflow_jobs(
                &path(".github/workflows/ci.yml"),
                &diff_gitleaks
            ))
            .is_some()
        );
    }

    #[test]
    fn mbx_linker_default_and_oxlint_parity_are_refused() {
        let old = b"[env]\nMBX_LINKER_DEFAULT = \"mold\"\n";
        assert!(message(check_mise_config(&path("mise.toml"), old)).is_some());
        assert!(message(check_workflow_text(
            &path(".github/workflows/ci.yml"),
            "jobs:\n  j:\n    env:\n      MBX_LINKER_DEFAULT: mold\n    steps:\n      - run: cargo test\n"
        )).is_some());
        let package = r#"{"devDependencies":{"oxlint":"1.93.0"}}"#;
        let mut repo = RepoView::default();
        let mise = path("mise.toml");
        repo.tracked_paths.insert(mise.clone());
        repo.files
            .insert(mise, b"[tools]\noxlint = \"1.90.0\"\n".to_vec());
        let pkg_path = path("package.json");
        let package_bytes = package.as_bytes().to_vec();
        let packages = [(&pkg_path, &package_bytes)];
        assert!(message(check_oxlint_parity(&repo, &packages)).is_some());
    }

    #[test]
    fn hk_pkl_gitleaks_needs_ignore_allow() {
        assert!(message(check_hk_pkl("gitleaks git . --config .gitleaks.toml")).is_some());
        assert!(
            message(check_hk_pkl(
                "gitleaks git . --diff HEAD~1 --ignore-gitleaks-allow"
            ))
            .is_some()
        );
        assert!(
            message(check_hk_pkl(
                "gitleaks git . --ignore-gitleaks-allow --config .gitleaks.toml"
            ))
            .is_none()
        );
    }

    #[test]
    fn prettier_package_dependency_is_refused() {
        let package = r#"{"devDependencies":{"prettier":"3.6.0"}}"#;
        assert!(message(check_package_json(&path("package.json"), package)).is_some());
        let clean = r#"{"devDependencies":{"oxfmt":"0.1.0"}}"#;
        assert!(message(check_package_json(&path("package.json"), clean)).is_none());
    }
}
