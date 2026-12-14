// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use velnor_test_support::ScratchDir;

use super::server::MockServer;
use crate::homebrew_update::world::{TASKROCK_IDENTITY, World, document, platforms};
use crate::io::Repo;
use crate::support::fresh_dir;

pub(super) const TOKEN: &str = "ghs_propose_test_secret_token_42";
pub(super) const TAP_REPO: &str = "tailrocks/homebrew-tap";
pub(super) const BOT_LOGIN: &str = "acme-tap-bot[bot]";
pub(super) const BOT_EMAIL: &str = "123456+acme-tap-bot[bot]@users.noreply.github.com";

pub(super) fn real_git() -> PathBuf {
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let candidate = dir.join("git");
        if candidate.is_file() {
            return candidate;
        }
    }
    unreachable!("git not found in PATH");
}

fn sh_quote(text: &str) -> String {
    text.replace('\'', "'\\''")
}

fn git_shim_script(
    shim_log: &Path,
    bare_repo: &Path,
    pre_capture: Option<&Path>,
    before_flag: &Path,
    race_sha: &str,
    race_ref: &str,
    push_leak: &str,
) -> String {
    let capture = pre_capture.map_or_default(|p| p.to_string_lossy().into_owned());
    let target_ref = if race_ref.is_empty() {
        "refs/heads/velnor/formula/taskrock"
    } else {
        race_ref
    };
    format!(
        "#!/bin/sh\nREAL_GIT='{}'\nBARE_REPO='{}'\nGIT_SHIM_LOG='{}'\nGIT_PRE_CAPTURE='{}'\nGIT_BEFORE_FLAG='{}'\nGIT_SIMULATE_RACE_SHA='{}'\nGIT_SIMULATE_RACE_REF='{}'\nGIT_PUSH_LEAK='{}'\n{{\n  printf 'call\\n'\n  for argument in \"$@\"; do printf 'arg:%s\\n' \"$argument\"; done\n  printf 'git_config_count:%s\\n' \"${{GIT_CONFIG_COUNT-unset}}\"\n  printf 'git_config_key_0:%s\\n' \"${{GIT_CONFIG_KEY_0-unset}}\"\n  printf 'git_config_value_0:%s\\n' \"${{GIT_CONFIG_VALUE_0-unset}}\"\n  printf 'git_config_key_1:%s\\n' \"${{GIT_CONFIG_KEY_1-unset}}\"\n  printf 'git_config_value_1:%s\\n' \"${{GIT_CONFIG_VALUE_1-unset}}\"\n  printf 'git_terminal_prompt:%s\\n' \"${{GIT_TERMINAL_PROMPT-unset}}\"\n  printf 'github_token:%s\\n' \"${{GITHUB_TOKEN-unset}}\"\n  printf 'gh_token:%s\\n' \"${{GH_TOKEN-unset}}\"\n}} >> \"$GIT_SHIM_LOG\"\nif [ -n \"$GIT_PRE_CAPTURE\" ] && [ -f \"$GIT_PRE_CAPTURE\" ] && [ ! -f \"$GIT_BEFORE_FLAG\" ]; then\n  cp \"$GIT_PRE_CAPTURE\" \"$GIT_BEFORE_FLAG\"\nfi\nis_push=0\nfor argument in \"$@\"; do\n  if [ \"$argument\" = push ]; then is_push=1; fi\ndone\nif [ \"$is_push\" = 1 ] && [ -n \"$GIT_SIMULATE_RACE_SHA\" ]; then\n  \"$REAL_GIT\" --git-dir=\"$BARE_REPO\" update-ref \"$GIT_SIMULATE_RACE_REF\" \"$GIT_SIMULATE_RACE_SHA\"\nfi\nif [ \"$is_push\" = 1 ] && [ -n \"$GIT_PUSH_LEAK\" ]; then\n  printf 'fatal: remote error header=%s token=%s\\n' \"${{GIT_CONFIG_VALUE_1-}}\" \"$GIT_PUSH_LEAK\" >&2\n  exit 1\nfi\nfirst=1\nfor argument in \"$@\"; do\n  case \"$argument\" in\n    https://github.example.test/*) arg=\"file://$BARE_REPO\" ;;\n    *) arg=\"$argument\" ;;\n  esac\n  if [ \"$first\" = 1 ]; then set --; first=0; fi\n  set -- \"$@\" \"$arg\"\ndone\nexec \"$REAL_GIT\" \"$@\"\n",
        sh_quote(&real_git().to_string_lossy()),
        sh_quote(&bare_repo.to_string_lossy()),
        sh_quote(&shim_log.to_string_lossy()),
        sh_quote(&capture),
        sh_quote(&before_flag.to_string_lossy()),
        sh_quote(race_sha),
        sh_quote(target_ref),
        sh_quote(push_leak),
    )
}

pub(super) struct ProposeHarness {
    pub(super) checkout: Repo,
    _scratch: ScratchDir,
    pub(super) remote_root: PathBuf,
    pub(super) bare_repo: PathBuf,
    pub(super) candidate: PathBuf,
    pub(super) server: MockServer,
    pub(super) shim_dir: PathBuf,
    pub(super) shim_log: PathBuf,
    pub(super) merged_capture: PathBuf,
    pub(super) before_git_capture: PathBuf,
    pub(super) server_url: String,
    pub(super) env_overrides: Vec<(String, String)>,
}

impl ProposeHarness {
    pub(super) fn new(name: &str) -> Self {
        let scratch = fresh_dir("velnor-ci-propose", name);
        let root = fs::canonicalize(&*scratch).unwrap_or_else(|e| unreachable!("{e}"));
        let remote_root = root.join("remotes");
        let bare_repo = remote_root.join("tailrocks/homebrew-tap.git");
        fs::create_dir_all(&bare_repo).unwrap_or_else(|e| unreachable!("{e}"));
        let status = Command::new("git")
            .args(["init", "--bare", "--initial-branch=main"])
            .arg(&bare_repo)
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(status.status.success(), "git init --bare failed");

        let checkout = Repo::new_under(&root, "checkout");
        checkout.write(
            ".velnor/homebrew.toml",
            &document(TASKROCK_IDENTITY, &platforms("taskrock")),
        );
        checkout.write(".github/workflows/update-formula.yml", "name: update\n");
        checkout.write(".github/workflows/formula-check.yml", "name: check\n");
        checkout.write("README.md", "tap\n");
        checkout.commit();
        checkout.git(&["branch", "-M", "main"]);
        checkout.git(&["remote", "add", "origin", &bare_repo.to_string_lossy()]);
        checkout.git(&["push", "--quiet", "-u", "origin", "main"]);

        let candidate = checkout.root().join("candidate");
        fs::create_dir_all(candidate.join("Formula")).unwrap_or_else(|e| unreachable!("{e}"));

        let shim_dir = root.join("shim");
        fs::create_dir_all(&shim_dir).unwrap_or_else(|e| unreachable!("{e}"));
        let shim_log = root.join("git-shim.log");
        let merged_capture = root.join("merged-output.log");
        let before_git_capture = root.join("before-git.log");

        let server = MockServer::start(bare_repo.clone());
        let harness = Self {
            checkout,
            _scratch: scratch,
            remote_root,
            bare_repo,
            candidate,
            server,
            shim_dir,
            shim_log,
            merged_capture,
            before_git_capture,
            server_url: "https://github.example.test".to_owned(),
            env_overrides: Vec::new(),
        };
        harness.write_git_shim(None);
        harness
    }

    fn write_git_shim(&self, pre_capture: Option<&Path>) {
        let mut race_sha = "";
        let mut race_ref = "";
        let mut push_leak = "";
        for (key, value) in &self.env_overrides {
            if key == "GIT_SIMULATE_RACE_SHA" {
                race_sha = value;
            } else if key == "GIT_SIMULATE_RACE_REF" {
                race_ref = value;
            } else if key == "GIT_PUSH_LEAK" {
                push_leak = value;
            }
        }
        let shim_git = self.shim_dir.join("git");
        fs::write(
            &shim_git,
            git_shim_script(
                &self.shim_log,
                &self.bare_repo,
                pre_capture,
                &self.before_git_capture,
                race_sha,
                race_ref,
                push_leak,
            ),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
        fs::set_permissions(&shim_git, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(super) fn write_candidate(&self, name: &str, content: &str) {
        let dir = self.candidate.join("Formula");
        fs::create_dir_all(&dir).unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(dir.join(format!("{name}.rb")), content).unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(super) fn bare_ref(&self, full_ref: &str) -> Option<String> {
        super::server::bare_ref_sha(&self.bare_repo, full_ref)
    }

    pub(super) fn head_sha(&self) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(self.checkout.root())
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    pub(super) fn seed_remote_commit_as(
        &self,
        full_ref: &str,
        files: &[(&str, &str)],
        message: &str,
        author_name: &str,
        author_email: &str,
    ) -> String {
        let parent = self.head_sha();
        let idx = self.checkout.root().join(".git/propose-seed-index");
        let _ = fs::remove_file(&idx);
        let run_idx = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(self.checkout.root())
                .args(args)
                .env("GIT_INDEX_FILE", &idx)
                .output()
                .unwrap_or_else(|e| unreachable!("{e}"));
            assert!(output.status.success(), "{args:?}");
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        };
        run_idx(&["read-tree", &parent]);
        for (path, content) in files {
            let mut hash = Command::new("git")
                .arg("-C")
                .arg(self.checkout.root())
                .args(["hash-object", "-w", "--stdin"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap_or_else(|e| unreachable!("{e}"));
            hash.stdin
                .take()
                .unwrap_or_else(|| unreachable!("stdin"))
                .write_all(content.as_bytes())
                .unwrap_or_else(|e| unreachable!("{e}"));
            let out = hash
                .wait_with_output()
                .unwrap_or_else(|e| unreachable!("{e}"));
            let blob = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            run_idx(&[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("100644,{blob},{path}"),
            ]);
        }
        let tree = run_idx(&["write-tree"]);
        let _ = fs::remove_file(&idx);

        let mut commit = Command::new("git")
            .arg("-C")
            .arg(self.checkout.root())
            .args([
                "-c",
                "commit.gpgsign=false",
                "commit-tree",
                &tree,
                "-p",
                &parent,
            ])
            .env("GIT_AUTHOR_NAME", author_name)
            .env("GIT_AUTHOR_EMAIL", author_email)
            .env("GIT_COMMITTER_NAME", author_name)
            .env("GIT_COMMITTER_EMAIL", author_email)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap_or_else(|e| unreachable!("{e}"));
        commit
            .stdin
            .take()
            .unwrap_or_else(|| unreachable!("stdin"))
            .write_all(message.as_bytes())
            .unwrap_or_else(|e| unreachable!("{e}"));
        let cout = commit
            .wait_with_output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        let commit_sha = String::from_utf8_lossy(&cout.stdout).trim().to_owned();
        let push = Command::new("git")
            .arg("-C")
            .arg(self.checkout.root())
            .args([
                "push",
                "--quiet",
                &self.bare_repo.to_string_lossy(),
                &format!("{commit_sha}:{full_ref}"),
            ])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(push.status.success());
        commit_sha
    }

    pub(super) fn seed_remote_proposal_commit(
        &self,
        full_ref: &str,
        formula_path: &str,
        formula_text: &str,
        version: &str,
    ) -> String {
        let message = format!("taskrock {version}\n\nSigned-off-by: {BOT_LOGIN} <{BOT_EMAIL}>\n");
        self.seed_remote_commit_as(
            full_ref,
            &[(formula_path, formula_text)],
            &message,
            BOT_LOGIN,
            BOT_EMAIL,
        )
    }

    pub(super) fn run(&self) -> Output {
        self.run_in(
            self.checkout.root(),
            &["homebrew", "propose", "--candidate-dir", "candidate"],
        )
    }

    pub(super) fn run_with(&self, args: &[&str]) -> Output {
        self.run_in(self.checkout.root(), args)
    }

    pub(super) fn run_in(&self, cwd: &Path, args: &[&str]) -> Output {
        self.write_git_shim(None);
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        let mut paths = vec![self.shim_dir.clone()];
        paths.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let joined = std::env::join_paths(paths).unwrap_or_else(|e| unreachable!("{e}"));
        command
            .current_dir(cwd)
            .args(args)
            .env_clear()
            .env("HOME", std::env::temp_dir())
            .env("TMPDIR", std::env::temp_dir())
            .env("GITHUB_TOKEN", TOKEN)
            .env("GH_TOKEN", "ghp_should_be_cleared_before_git")
            .env("GITHUB_REPOSITORY", TAP_REPO)
            .env("GITHUB_SERVER_URL", &self.server_url)
            .env("GITHUB_API_URL", &self.server.api)
            .env("PATH", joined);
        for (key, value) in &self.env_overrides {
            if key != "GIT_SIMULATE_RACE_SHA"
                && key != "GIT_SIMULATE_RACE_REF"
                && key != "GIT_PUSH_LEAK"
            {
                command.env(key, value);
            }
        }
        command.output().unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(super) fn run_capturing_merged(&self) -> (std::process::ExitStatus, String, String) {
        let _ = fs::remove_file(&self.before_git_capture);
        self.write_git_shim(Some(&self.merged_capture));
        let file = File::create(&self.merged_capture).unwrap_or_else(|e| unreachable!("{e}"));
        let err_file = file.try_clone().unwrap_or_else(|e| unreachable!("{e}"));
        let mut paths = vec![self.shim_dir.clone()];
        paths.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_else(|| unreachable!("PATH")),
        ));
        let joined = std::env::join_paths(paths).unwrap_or_else(|e| unreachable!("{e}"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .current_dir(self.checkout.root())
            .args(["homebrew", "propose", "--candidate-dir", "candidate"])
            .env_clear()
            .env("HOME", std::env::temp_dir())
            .env("TMPDIR", std::env::temp_dir())
            .env("GITHUB_TOKEN", TOKEN)
            .env("GITHUB_REPOSITORY", TAP_REPO)
            .env("GITHUB_SERVER_URL", &self.server_url)
            .env("GITHUB_API_URL", &self.server.api)
            .env("GITHUB_ACTIONS", "true")
            .env("PATH", joined)
            .stdout(Stdio::from(file))
            .stderr(Stdio::from(err_file));
        let status = command.status().unwrap_or_else(|e| unreachable!("{e}"));
        let all = fs::read_to_string(&self.merged_capture).unwrap_or_default();
        let before = fs::read_to_string(&self.before_git_capture).unwrap_or_default();
        (status, all, before)
    }
}

pub(super) fn taskrock_formula(version: &str) -> String {
    World::taskrock()
        .expected("taskrock")
        .replace("0.4.1", version)
}

pub(super) fn extraheader_encoded() -> String {
    STANDARD.encode(format!("x-access-token:{TOKEN}"))
}
