// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::cli::{PreviewStatusArgs, PreviewTagArgs, PreviewVersionArgs, PrunePreviewsArgs};
use crate::error::CiError;
use crate::escape::inert;
use crate::github::Repo;
use crate::release_commit::full_sha;
use crate::release_preview::{
    AssetReader, Inspected, NoPins, PreviewState, TapPins, VersionVerifier, inspect_preview, lines,
    open_preview, preview_attestation_argv, preview_version, prune_previews,
};

use super::http::{DEFAULT_TIMEOUT, HttpGitHub, StrictGitHub, trusted_api};

const GH_VERSION_VARIABLE: &str = "VELNOR_GH_VERSION";
const VERSION_ASSET_LIMIT: u64 = 128;

static SCRATCH_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct PreviewEnv {
    token: String,
    api: String,
    gh_version: String,
}

fn preview_env(need_gh: bool) -> Result<PreviewEnv, CiError> {
    let token = super::token()?;
    if token.is_empty() {
        return Err(CiError::new("set GITHUB_TOKEN to a GitHub token"));
    }
    let api = super::api_url();
    if !trusted_api(&api) {
        return Err(CiError::new(
            "GITHUB_API_URL must use HTTPS or loopback HTTP",
        ));
    }
    let gh_version = if need_gh {
        std::env::var(GH_VERSION_VARIABLE)
            .ok()
            .filter(|version| !version.is_empty())
            .ok_or_else(|| {
                CiError::new(format!(
                    "set {GH_VERSION_VARIABLE} to the pinned gh version"
                ))
            })?
    } else {
        String::new()
    };
    Ok(PreviewEnv {
        token,
        api,
        gh_version,
    })
}

struct HttpAssetReader<'a> {
    client: &'a StrictGitHub,
    api: &'a str,
}

impl AssetReader for HttpAssetReader<'_> {
    fn read_version(&self, repo: &Repo, asset_id: u64) -> Result<Vec<u8>, CiError> {
        let path = format!("/repos/{repo}/releases/assets/{asset_id}");
        let what = format!("GET {path}");
        let url = format!("{}{path}", self.api);
        let mut response =
            self.client
                .0
                .strict_raw_get(&what, &url, "application/octet-stream", true)?;
        let status = response.status().as_u16();
        if status == 200 {
            return self
                .client
                .0
                .strict_read_body(&what, &mut response, VERSION_ASSET_LIMIT);
        }
        if status != 302 {
            return Err(self.client.0.strict_status_error(&what, &mut response));
        }
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| CiError::new(format!("{what}: 302 redirect missing Location")))?;
        if !valid_asset_redirect(self.api, location) {
            return Err(CiError::new(format!(
                "{what}: refused asset redirect Location"
            )));
        }
        let mut storage = self.client.0.strict_raw_get(
            "GET asset storage",
            location,
            "application/octet-stream",
            false,
        )?;
        if storage.status().as_u16() != 200 {
            return Err(self
                .client
                .0
                .strict_status_error("GET asset storage", &mut storage));
        }
        self.client
            .0
            .strict_read_body("GET asset storage", &mut storage, VERSION_ASSET_LIMIT)
    }
}

fn valid_asset_redirect(api: &str, location: &str) -> bool {
    if location.is_empty()
        || location
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return false;
    }
    let Ok(target) = location.parse::<ureq::http::Uri>() else {
        return false;
    };
    if target
        .authority()
        .is_some_and(|auth| auth.as_str().contains('@'))
    {
        return false;
    }
    match target.scheme_str() {
        Some("https") => target.host().is_some(),
        Some("http") => {
            is_loopback_http(api) && matches!(target.host(), Some("127.0.0.1" | "localhost"))
        }
        _ => false,
    }
}

fn is_loopback_http(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else {
        return false;
    };
    uri.scheme_str() == Some("http") && matches!(uri.host(), Some("127.0.0.1" | "localhost"))
}

struct Scratch(PathBuf);

impl Scratch {
    fn create() -> Result<Self, CiError> {
        let path = std::env::temp_dir().join(format!(
            "velnor-preview-verify-{}-{}",
            std::process::id(),
            SCRATCH_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| CiError::new(format!("cannot create {}: {e}", path.display())))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

struct GhVersionVerifier {
    gh_version: String,
    token: String,
}

impl GhVersionVerifier {
    fn redact(&self, text: &str) -> String {
        let scrubbed = if self.token.is_empty() {
            text.to_owned()
        } else {
            text.replace(&self.token, "***")
        };
        inert(&scrubbed)
    }
}

impl VersionVerifier for GhVersionVerifier {
    fn verify(
        &self,
        repo: &Repo,
        bytes: &[u8],
        default_branch: &str,
        commit: &str,
    ) -> Result<(), CiError> {
        let scratch = Scratch::create()?;
        let file = scratch.path().join("VERSION");
        fs::write(&file, bytes)
            .map_err(|e| CiError::new(format!("cannot write {}: {e}", file.display())))?;
        let argv = preview_attestation_argv(repo, &file, default_branch, commit);
        let output = Command::new("mise")
            .args(["--no-config", "--no-env", "--no-hooks", "exec"])
            .arg(format!("gh@{}", self.gh_version))
            .args(["--", "gh"])
            .args(&argv)
            .env("GH_TOKEN", &self.token)
            .env_remove("GITHUB_TOKEN")
            .output()
            .map_err(|e| CiError::new(self.redact(&format!("cannot start mise: {e}"))))?;
        if output.status.success() {
            return Ok(());
        }
        let detail = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        Err(CiError::new(format!(
            "gh attestation verify VERSION failed with {}: {}",
            output.status,
            self.redact(detail.trim())
        )))
    }
}

pub(super) fn run_preview_version(args: &PreviewVersionArgs) -> Result<String, CiError> {
    let commit = full_sha("the commit", &args.commit)?;
    let shallow = git(&["rev-parse", "--is-shallow-repository"])?;
    if shallow != "false" {
        return Err(CiError::new(
            "the checkout is shallow; check out with fetch-depth: 0 so the preview number can be counted",
        ));
    }
    let head = git(&["rev-parse", "--verify", "HEAD"])?;
    if head != commit {
        return Err(CiError::new(format!(
            "HEAD is {head}, not the commit {commit}"
        )));
    }
    let count_text = git(&["rev-list", "--count", &commit])?;
    let count: u64 = count_text.parse().map_err(|error| {
        CiError::new(format!(
            "git rev-list --count {commit} returned {count_text:?}: {error}"
        ))
    })?;
    let metadata = args
        .metadata
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    let version = preview_version(&metadata, &args.packages, count, &commit)?;
    let text = format!("version={version}\n");
    super::append_outputs(&text)?;
    Ok(text)
}

pub(super) fn run_preview_status(args: &PreviewStatusArgs) -> Result<String, CiError> {
    let commit = full_sha("the commit", &args.commit)?;
    let env = preview_env(true)?;
    let client = StrictGitHub(HttpGitHub::strict(
        env.api.clone(),
        env.token.clone(),
        DEFAULT_TIMEOUT,
    ));
    let assets = HttpAssetReader {
        client: &client,
        api: &env.api,
    };
    let verifier = GhVersionVerifier {
        gh_version: env.gh_version,
        token: env.token,
    };
    let inspected = inspect_preview(
        &client,
        &assets,
        &verifier,
        &args.repo,
        &commit,
        &args.archives,
        None,
    )
    .map_err(|error| client.0.redact_error(error))?;
    emit_inspected(&commit, &inspected)
}

pub(super) fn run_preview_tag(args: &PreviewTagArgs) -> Result<String, CiError> {
    let commit = full_sha("the commit", &args.commit)?;
    if !args.version.is_of(&commit) {
        return Err(CiError::new(format!(
            "the version {} is not of the commit {commit}",
            args.version
        )));
    }
    let env = preview_env(true)?;
    let client = StrictGitHub(HttpGitHub::strict(
        env.api.clone(),
        env.token.clone(),
        DEFAULT_TIMEOUT,
    ));
    let assets = HttpAssetReader {
        client: &client,
        api: &env.api,
    };
    let verifier = GhVersionVerifier {
        gh_version: env.gh_version,
        token: env.token,
    };
    let inspected = open_preview(
        &client,
        &assets,
        &verifier,
        &args.repo,
        &commit,
        &args.version,
        &args.archives,
    )
    .map_err(|error| client.0.redact_error(error))?;
    emit_inspected(&commit, &inspected)
}

pub(super) fn run_prune_previews(args: &PrunePreviewsArgs) -> Result<String, CiError> {
    let keep_tags: BTreeSet<String> = args.keep_tags.iter().cloned().collect();
    let env = preview_env(false)?;
    let client = StrictGitHub(HttpGitHub::strict(env.api, env.token, DEFAULT_TIMEOUT));
    let now = super::now_seconds();
    let result = match &args.tap {
        Some(tap) => {
            let pins = TapPins::new(&client, args.repo.clone(), tap)?;
            prune_previews(&client, &args.repo, args.keep, &keep_tags, &pins, now)
        }
        None => prune_previews(&client, &args.repo, args.keep, &keep_tags, &NoPins, now),
    };
    result.map_err(|error| client.0.redact_error(error))
}

fn emit_inspected(commit: &str, inspected: &Inspected) -> Result<String, CiError> {
    let text = lines(inspected);
    super::append_outputs(&text)?;
    if inspected.state == PreviewState::Superseded {
        eprintln!("skip preview {commit}: default branch has advanced");
    }
    Ok(text)
}

fn git(args: &[&str]) -> Result<String, CiError> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|error| CiError::new(format!("cannot run git: {error}")))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        Err(CiError::new(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}
