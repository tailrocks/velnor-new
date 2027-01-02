// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! Repository policy guards run by `velnor-gen check` and `velnor-gen generate`:
//! banned `sccache` wrappers, the `mbx >= 2.7.0` floor, Oxc soundness defaults
//! (`TSRS_FAST=0`, thread caps, `oxfmt`), version floors and `gitleaks`
//! `--ignore-gitleaks-allow`. They read the tracked files of the checkout, not
//! only the generated workflow.

use std::path::Path;

use velnor_model::{RepoPath, RepoView};

use files::{
    check_cargo_config, check_hk_pkl, check_mise_config, check_oxlint_parity, check_package_json,
};
use workflow::check_workflow;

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

mod files;
mod gitleaks;
mod workflow;

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::workflow::*;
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
