// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, DirBuilder};
use std::io::Write as _;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use velnor_release::TapRepo;

use super::super::REPOSITORY_VARIABLE;
use crate::error::CiError;
use crate::homebrew_propose::{
    BotIdentity, git_extraheader_key, git_extraheader_value, redact_diagnostic, remote_url,
    validate_server_url,
};
use crate::io::http::{DEFAULT_TIMEOUT, HttpGitHub, same_origin, trusted_api};
use crate::io::{api_url, current_dir, token};

const SERVER_VARIABLE: &str = "GITHUB_SERVER_URL";
const GRAPHQL_VARIABLE: &str = "GITHUB_GRAPHQL_URL";
const DEFAULT_SERVER: &str = "https://github.com";

const GUARDED_GIT_SETTINGS: &[(&str, &str)] = &[
    ("commit.gpgsign", "false"),
    ("core.hooksPath", "/dev/null"),
    ("core.fsmonitor", "false"),
    ("core.sshCommand", "ssh"),
    ("protocol.ext.allow", "never"),
    ("credential.helper", ""),
    ("http.followRedirects", "false"),
    ("gc.auto", "0"),
    ("maintenance.auto", "false"),
];

const SCRUBBED_GIT_VARS: &[&str] = &[
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG",
    "GIT_TRACE",
    "GIT_TRACE_CURL",
    "GIT_CURL_VERBOSE",
];

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(super) struct ProposeContext {
    pub(super) checkout: PathBuf,
    pub(super) tap: TapRepo,
    pub(super) server: String,
    pub(super) remote: String,
    pub(super) token: String,
    pub(super) extraheader_encoded: String,
    pub(super) extraheader_value: String,
    pub(super) github: HttpGitHub,
}

impl ProposeContext {
    pub(super) fn from_env() -> Result<Self, CiError> {
        let token = token()?;
        if token.is_empty() {
            return Err(CiError::new("set GITHUB_TOKEN to a GitHub token"));
        }
        let repository = std::env::var(REPOSITORY_VARIABLE).map_err(|_| {
            CiError::new(format!("set {REPOSITORY_VARIABLE} to the tap repository"))
        })?;
        let tap = TapRepo::parse(&repository).ok_or_else(|| {
            CiError::new("this repository is not a tap: its name must start with homebrew-")
        })?;
        let server = std::env::var(SERVER_VARIABLE)
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_SERVER.to_owned());
        let server = validate_server_url(&server)?;
        let api = api_url();
        if !trusted_api(&api) {
            return Err(CiError::new(
                "GITHUB_API_URL must use HTTPS or loopback HTTP",
            ));
        }
        let graphql = std::env::var(GRAPHQL_VARIABLE)
            .ok()
            .filter(|value| !value.is_empty());
        if let Some(ref endpoint) = graphql
            && !same_origin(&api, endpoint)
        {
            return Err(CiError::new(
                "GITHUB_GRAPHQL_URL must match GITHUB_API_URL origin without credentials",
            ));
        }
        let remote = remote_url(&server, &tap)?;
        let (extraheader_encoded, extraheader_value) = git_extraheader_value(&token);
        let mut github = HttpGitHub::strict(api, token.clone(), DEFAULT_TIMEOUT)
            .with_redactions(vec![extraheader_encoded.clone()]);
        if let Some(endpoint) = graphql {
            github = github.with_graphql(endpoint);
        }
        let checkout = current_dir()?;
        Ok(Self {
            checkout,
            tap,
            server,
            remote,
            token,
            extraheader_encoded,
            extraheader_value,
            github,
        })
    }

    pub(super) fn secrets(&self) -> [&str; 2] {
        [self.token.as_str(), self.extraheader_encoded.as_str()]
    }

    pub(super) fn redact(&self, text: &str) -> String {
        redact_diagnostic(text, &self.secrets())
    }

    pub(super) fn git_output(
        &self,
        args: &[&str],
        bot: Option<&BotIdentity>,
        with_auth: bool,
        stdin: Option<&[u8]>,
        index_file: Option<&Path>,
    ) -> Result<(ExitStatus, Vec<u8>, Vec<u8>), CiError> {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.checkout);
        for (key, value) in GUARDED_GIT_SETTINGS {
            command.arg("-c").arg(format!("{key}={value}"));
        }
        command.args(args);
        for var in SCRUBBED_GIT_VARS {
            command.env_remove(var);
        }
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0");
        if let Some(identity) = bot {
            let login = identity.login();
            let email = identity.email();
            command
                .env("GIT_AUTHOR_NAME", &login)
                .env("GIT_AUTHOR_EMAIL", &email)
                .env("GIT_COMMITTER_NAME", &login)
                .env("GIT_COMMITTER_EMAIL", &email);
        }
        if let Some(path) = index_file {
            command.env("GIT_INDEX_FILE", path);
        }
        if with_auth && self.remote.starts_with("https://") {
            let header_key = git_extraheader_key(&self.remote);
            command
                .env("GIT_CONFIG_COUNT", "2")
                .env("GIT_CONFIG_KEY_0", &header_key)
                .env("GIT_CONFIG_VALUE_0", "")
                .env("GIT_CONFIG_KEY_1", &header_key)
                .env("GIT_CONFIG_VALUE_1", &self.extraheader_value);
        }
        command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| CiError::new(format!("cannot run git: {error}")))?;
        if let Some(bytes) = stdin
            && let Some(mut pipe) = child.stdin.take()
        {
            pipe.write_all(bytes)
                .map_err(|error| CiError::new(format!("cannot write to git stdin: {error}")))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|error| CiError::new(format!("cannot wait for git: {error}")))?;
        Ok((output.status, output.stdout, output.stderr))
    }

    pub(super) fn git(
        &self,
        args: &[&str],
        bot: Option<&BotIdentity>,
        with_auth: bool,
        stdin: Option<&[u8]>,
        index_file: Option<&Path>,
    ) -> Result<Vec<u8>, CiError> {
        let (status, stdout, stderr) = self.git_output(args, bot, with_auth, stdin, index_file)?;
        if !status.success() {
            let detail = self.redact(String::from_utf8_lossy(&stderr).trim());
            return Err(CiError::new(format!(
                "git {} failed: {detail}",
                self.redact(&args.join(" "))
            )));
        }
        Ok(stdout)
    }
}

pub(super) struct TempIndex {
    dir: PathBuf,
    pub(super) path: PathBuf,
}

impl TempIndex {
    pub(super) fn create() -> Result<Self, CiError> {
        let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("velnor-propose-{}-{seq}", std::process::id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|error| CiError::new(format!("cannot create {}: {error}", dir.display())))?;
        let path = dir.join("index");
        Ok(Self { dir, path })
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
