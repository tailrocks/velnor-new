// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use anyhow::{Result, ensure};

use super::super::TrustedFacts;
use super::super::tests::Scratch;

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()?;
    ensure!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub(super) fn facts_at(server: &str, sha: &str) -> Result<TrustedFacts> {
    Ok(TrustedFacts::parse(
        format!(
            r#"{{"repository_id": 1, "repository": "tailrocks/velnor-new",
"server_url": "{server}", "default_branch": "main", "sha": "{sha}", "run_id": 1,
"run_attempt": 1, "event_name": "push", "event": {{"kind": "branch", "branch": "main"}}}}"#
        )
        .as_bytes(),
    )?)
}

pub(super) fn absent() -> Result<TrustedFacts> {
    facts_at("file:///nonexistent-velnor-upstream", &"a".repeat(40))
}

pub(super) struct Upstream {
    scratch: Scratch,
    pub(super) sha: String,
}

impl Upstream {
    pub(super) fn new() -> Result<Self> {
        let scratch = Scratch::new()?;
        let bare = scratch.0.join("up/tailrocks/velnor-new.git");
        let work = scratch.0.join("work");
        std::fs::create_dir_all(&bare)?;
        std::fs::create_dir_all(&work)?;
        git(&bare, &["init", "-q", "--bare", "-b", "main"])?;
        git(&work, &["init", "-q", "-b", "main"])?;
        std::fs::write(work.join("file"), "x")?;
        std::fs::write(work.join("mise.toml"), "[settings]\nlockfile = true\n")?;
        std::fs::write(work.join("mise.lock"), "[tools]\n")?;
        std::fs::write(
            work.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"1.90.0\"\n",
        )?;
        git(
            &work,
            &[
                "add",
                "file",
                "mise.toml",
                "mise.lock",
                "rust-toolchain.toml",
            ],
        )?;
        git(&work, &["commit", "-q", "-m", "first"])?;
        git(&work, &["push", "-q", &bare.display().to_string(), "main"])?;
        let sha = git(&work, &["rev-parse", "HEAD"])?;
        Ok(Self { scratch, sha })
    }

    pub(super) fn bare(&self) -> std::path::PathBuf {
        self.scratch.0.join("up/tailrocks/velnor-new.git")
    }

    pub(super) fn facts(&self) -> Result<TrustedFacts> {
        facts_at(
            &format!("file://{}", self.scratch.0.join("up").display()),
            &self.sha,
        )
    }
}

pub(super) fn refs(mirror: &Path) -> Result<String> {
    git(mirror, &["--git-dir", ".", "for-each-ref"])
}
