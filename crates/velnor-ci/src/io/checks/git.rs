// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

use crate::check_spec::SPEC_PATH;
use crate::error::CiError;
use crate::escape::inert;

const SPEC_LIMIT: usize = 64 * 1024;

pub(super) struct Git<'a> {
    pub(super) program: PathBuf,
    pub(super) root: &'a Path,
}

impl Git<'_> {
    fn output(&self, args: &[&str]) -> Result<Output, CiError> {
        Command::new(&self.program)
            .arg("--no-replace-objects")
            .arg("-C")
            .arg(self.root)
            .args(args)
            .output()
            .map_err(|e| CiError::new(format!("cannot run git: {e}")))
    }

    fn line(&self, args: &[&str]) -> Result<Option<String>, CiError> {
        let output = self.output(args)?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
    }

    pub(super) fn trusted_base(&self, base: &str) -> Result<String, CiError> {
        if !matches!(base.len(), 40 | 64) || !base.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(CiError::new("--base is a full commit SHA"));
        }
        refuse_a_base_the_event_does_not_name(base)?;
        let base = self
            .line(&["rev-parse", "--verify", &format!("{base}^{{commit}}")])?
            .ok_or_else(|| {
                CiError::new("--base is not a commit of this checkout; fetch it first")
            })?;
        let head = self
            .line(&["rev-parse", "--verify", "HEAD"])?
            .ok_or_else(|| CiError::new("this checkout has no HEAD"))?;
        if base == head {
            return Err(CiError::new(
                "--base is HEAD, so the checks would come from the change under test",
            ));
        }
        if !self
            .output(&["merge-base", "--is-ancestor", &base, &head])?
            .status
            .success()
        {
            return Err(CiError::new("--base is not an ancestor of HEAD"));
        }
        Ok(base)
    }

    pub(super) fn refuse_stored_credentials(&self) -> Result<(), CiError> {
        let listed = self.output(&["config", "--local", "--includes", "--list", "-z"])?;
        if !listed.status.success() {
            return Err(CiError::new(
                "cannot read the git configuration of the checkout",
            ));
        }
        let held = String::from_utf8_lossy(&listed.stdout)
            .split('\0')
            .any(|entry| {
                let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
                (key.starts_with("http.") && key.ends_with(".extraheader"))
                    || key.starts_with("credential.")
                    || key == "core.sshcommand"
                    || has_userinfo(key)
                    || has_userinfo(value)
            });
        if held {
            Err(CiError::new(
                "the git configuration of the checkout holds a credential; check out with persist-credentials: false",
            ))
        } else {
            Ok(())
        }
    }

    pub(super) fn read_spec(&self, base: &str) -> Result<String, CiError> {
        let output = self.output(&["cat-file", "blob", &format!("{base}:{SPEC_PATH}")])?;
        if !output.status.success() {
            return Err(CiError::new(format!(
                "the base commit has no {SPEC_PATH}, so no check can be trusted"
            )));
        }
        if output.stdout.len() > SPEC_LIMIT {
            return Err(CiError::new(format!(
                "{SPEC_PATH} is over {SPEC_LIMIT} bytes"
            )));
        }
        String::from_utf8(output.stdout)
            .map_err(|_| CiError::new(format!("{SPEC_PATH} is not UTF-8")))
    }
}

fn has_userinfo(text: &str) -> bool {
    text.split_once("://").is_some_and(|(scheme, rest)| {
        let authority = rest.split('/').next().unwrap_or(rest);
        authority.split_once('@').is_some_and(|(userinfo, _)| {
            scheme.ends_with("http") || scheme.ends_with("https") || userinfo.contains(':')
        })
    })
}

fn named_on_the_default_branch<'a>(event: &str, payload: &'a Value) -> Option<&'a str> {
    let reference = std::env::var("GITHUB_REF").ok();
    let (sha, branch) = match event {
        "pull_request" => {
            let base = &payload["pull_request"]["base"];
            (&base["sha"], base["ref"].as_str())
        }
        "merge_group" => {
            let group = &payload["merge_group"];
            (&group["base_sha"], head_name(group["base_ref"].as_str()))
        }
        "push" => (&payload["before"], head_name(reference.as_deref())),
        _ => return None,
    };
    let default = payload["repository"]["default_branch"].as_str()?;
    sha.as_str().filter(|_| branch == Some(default))
}

fn head_name(reference: Option<&str>) -> Option<&str> {
    reference?.strip_prefix("refs/heads/")
}

fn refuse_a_base_the_event_does_not_name(base: &str) -> Result<(), CiError> {
    let payload = std::env::var_os("GITHUB_EVENT_PATH").filter(|path| !path.is_empty());
    if payload.is_none() && std::env::var_os("GITHUB_ACTIONS").is_none() {
        return Ok(());
    }
    let event = std::env::var("GITHUB_EVENT_NAME").unwrap_or_default();
    let payload = payload
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .ok_or_else(|| CiError::new("cannot read the event at GITHUB_EVENT_PATH"))?;
    match named_on_the_default_branch(&event, &payload) {
        Some(named) if named.eq_ignore_ascii_case(base) => Ok(()),
        _ => Err(CiError::new(format!(
            "--base is not the trusted base this {} event names",
            inert(&event)
        ))),
    }
}
