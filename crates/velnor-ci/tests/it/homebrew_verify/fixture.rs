// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod config;
use super::event::payload as event_payload;
use crate::homebrew_update::cli_server::{GH_VERSION, SHIM, Server, TOKEN, start};
use crate::homebrew_update::world::{
    COMMIT, TASKROCK_IDENTITY, World, config, document, platforms,
};
use crate::io::Repo;
use crate::support::fresh_dir;
pub(super) use config::{VELNOR_GEN_IDENTITY, two_formula_config, with_packages};
use config::{real_git, routes};

pub(super) const FORMULA: &str = "Formula/taskrock.rb";
pub(super) const CONFIG_PATH: &str = ".velnor/homebrew.toml";
pub(super) const WORKFLOW: &str = ".github/workflows/formula-check.yml";

const GIT_SHIM: &str = "#!/bin/sh
{
  printf 'call\\n'
  for argument in \"$@\"; do printf 'arg:%s\\n' \"$argument\"; done
  printf 'github_token:%s\\n' \"${GITHUB_TOKEN-unset}\"
} >> \"$GIT_LOG\"
exec \"$REAL_GIT\" \"$@\"
";

pub(super) fn taskrock_config() -> String {
    document(TASKROCK_IDENTITY, &platforms("taskrock"))
}
pub(super) fn named_config(name: &str) -> String {
    let identity = TASKROCK_IDENTITY.replace("name = \"taskrock\"", &format!("name = \"{name}\""));
    document(&identity, &platforms("taskrock"))
}
pub(super) fn newer() -> String {
    World::taskrock().expected("taskrock")
}

pub(super) fn older() -> String {
    newer().replace("v0.4.1", "v0.4.0")
}

pub(super) fn taskrock_named(name: &str) -> World {
    let identity = TASKROCK_IDENTITY.replace("name = \"taskrock\"", &format!("name = \"{name}\""));
    let mut world = World::new(config(&identity, &platforms("taskrock")), "v0.4.1", "0.4.1");
    world.files = World::taskrock().files;
    world
}

pub(super) fn base_files(formula: Option<&str>) -> Vec<(&'static str, String)> {
    let mut files = vec![
        (CONFIG_PATH, taskrock_config()),
        (WORKFLOW, "name: formula-check\n".to_owned()),
        ("README.md", "tap\n".to_owned()),
    ];
    if let Some(text) = formula {
        files.push((FORMULA, text.to_owned()));
    }
    files
}

fn identity_git(repo: &Repo, args: &[&str]) {
    let mut full = vec![
        "-c",
        "user.name=lab",
        "-c",
        "user.email=lab@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    full.extend_from_slice(args);
    repo.git(&full);
}

pub(super) fn remove(repo: &Repo, path: &str) {
    repo.git(&["rm", "--quiet", "--force", path]);
}

pub(super) fn symlink(repo: &Repo, target: &str, path: &str) {
    let full = repo.root().join(path);
    if fs::symlink_metadata(&full).is_ok() {
        fs::remove_file(&full).unwrap_or_else(|e| unreachable!("{e}"));
    }
    repo.link(target, path);
}

pub(super) fn add_blob(repo: &Repo, path: &str, text: &str) {
    let mut hash = Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["hash-object", "-w", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    hash.stdin
        .take()
        .unwrap_or_else(|| unreachable!("stdin"))
        .write_all(text.as_bytes())
        .unwrap_or_else(|e| unreachable!("{e}"));
    let output = hash
        .wait_with_output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let sha = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("100644,{sha},{path}"),
    ]);
}

pub(super) fn gitlink(repo: &Repo, path: &str) {
    let head = Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let sha = if head.status.success() {
        String::from_utf8_lossy(&head.stdout).trim().to_owned()
    } else {
        "0".repeat(40)
    };
    repo.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{sha},{path}"),
    ]);
}

pub(super) struct Scene {
    pub(super) repo: Repo,
}

impl Scene {
    pub(super) fn merged(name: &str, base: &[(&str, String)], edit: impl FnOnce(&Repo)) -> Self {
        Self::merged_over(name, base, |_| (), edit)
    }

    pub(super) fn merged_with_base_gitlink(
        name: &str,
        base: &[(&str, String)],
        path: &str,
        edit: impl FnOnce(&Repo),
    ) -> Self {
        let repo = Repo::new(name);
        let files: Vec<(&str, &str)> = base
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        repo.write_all(&files);
        repo.commit();
        gitlink(&repo, path);
        identity_git(&repo, &["commit", "--quiet", "--amend", "--no-edit"]);
        repo.git(&["branch", "-M", "main"]);
        repo.git(&["checkout", "--quiet", "-b", "topic"]);
        edit(&repo);
        repo.commit();
        repo.git(&["checkout", "--quiet", "main"]);
        repo.write_unstaged("later.txt", "later\n");
        repo.git(&["add", "later.txt"]);
        repo.commit();
        identity_git(
            &repo,
            &["merge", "--quiet", "--no-ff", "--message", "merge", "topic"],
        );
        Self { repo }
    }

    pub(super) fn merged_over(
        name: &str,
        base: &[(&str, String)],
        prepare: impl FnOnce(&Repo),
        edit: impl FnOnce(&Repo),
    ) -> Self {
        let repo = Repo::new(name);
        let files: Vec<(&str, &str)> = base
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        repo.write_all(&files);
        prepare(&repo);
        repo.commit();
        repo.git(&["branch", "-M", "main"]);
        repo.git(&["checkout", "--quiet", "-b", "topic"]);
        edit(&repo);
        repo.commit();
        repo.git(&["checkout", "--quiet", "main"]);
        repo.write_unstaged("later.txt", "later\n");
        repo.git(&["add", "later.txt"]);
        repo.commit();
        identity_git(
            &repo,
            &["merge", "--quiet", "--no-ff", "--message", "merge", "topic"],
        );
        Self { repo }
    }

    pub(super) fn single_parent(name: &str, base: &[(&str, String)]) -> Self {
        let repo = Repo::new(name);
        let files: Vec<(&str, &str)> = base
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        repo.write_all(&files);
        repo.commit();
        Self { repo }
    }

    pub(super) fn root(&self) -> &Path {
        self.repo.root()
    }

    pub(super) fn commit(&self, revision: &str) -> String {
        self.try_commit(revision).unwrap_or_default()
    }

    fn try_commit(&self, revision: &str) -> Option<String> {
        let output = Command::new("git")
            .arg("-C")
            .arg(self.root())
            .args(["rev-parse", revision])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    pub(super) fn event_shas(&self) -> (String, String) {
        if let Some(head) = self.try_commit("HEAD^2") {
            (self.commit("HEAD^1"), head)
        } else {
            let head = self.commit("HEAD");
            (head.clone(), head)
        }
    }
}

pub(super) struct Harness {
    scratch: velnor_test_support::ScratchDir,
    pub(super) server: Server,
    pub(super) repository: String,
    event: Option<PathBuf>,
}

impl Harness {
    pub(super) fn new(name: &str, worlds: &[&World]) -> Self {
        let scratch = fresh_dir("velnor-ci-homebrew-verify", name);
        let root = fs::canonicalize(&*scratch).unwrap_or_else(|e| unreachable!("{e}"));
        let shim_dir = root.join("shim");
        fs::create_dir_all(&shim_dir).unwrap_or_else(|e| unreachable!("{e}"));
        fs::create_dir_all(root.join("runner-temp")).unwrap_or_else(|e| unreachable!("{e}"));
        let harness = Self {
            scratch,
            server: start(routes(worlds)),
            repository: "tailrocks/homebrew-tap".to_owned(),
            event: None,
        };
        harness.install("mise", SHIM);
        harness.install("git", GIT_SHIM);
        harness
    }

    pub(super) fn root(&self) -> PathBuf {
        fs::canonicalize(&*self.scratch).unwrap_or_else(|e| unreachable!("{e}"))
    }

    fn shim_dir(&self) -> PathBuf {
        self.root().join("shim")
    }

    pub(super) fn install(&self, name: &str, script: &str) {
        let path = self.shim_dir().join(name);
        fs::write(&path, script).unwrap_or_else(|e| unreachable!("{e}"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(super) fn taps(&self) -> PathBuf {
        self.root().join("taps")
    }

    pub(super) fn record(&self) -> PathBuf {
        self.runner_temp().join("velnor-homebrew-detect.json")
    }

    pub(super) fn runner_temp(&self) -> PathBuf {
        self.root().join("runner-temp")
    }

    pub(super) fn output_file(&self) -> PathBuf {
        self.root().join("github-output.txt")
    }

    pub(super) fn outputs(&self) -> String {
        fs::read_to_string(self.output_file()).unwrap_or_default()
    }

    pub(super) fn git_log(&self) -> String {
        fs::read_to_string(self.root().join("git.log")).unwrap_or_default()
    }

    pub(super) fn attestations(&self) -> usize {
        fs::read_to_string(self.root().join("shim.log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| *line == "call")
            .count()
    }

    pub(super) fn staged(&self, directory: &str, name: &str) -> Option<String> {
        fs::read_to_string(
            self.taps()
                .join(directory)
                .join("Formula")
                .join(format!("{name}.rb")),
        )
        .ok()
    }

    pub(super) fn write_event(&mut self, scene: &Scene, head_ref: &str, head_repository: &str) {
        let path = self.root().join("event.json");
        fs::write(&path, event_payload(scene, head_ref, head_repository))
            .unwrap_or_else(|e| unreachable!("{e}"));
        self.event = Some(path);
    }

    pub(super) fn write_event_text(&mut self, text: &str) {
        let path = self.root().join("event.json");
        fs::write(&path, text).unwrap_or_else(|e| unreachable!("{e}"));
        self.event = Some(path);
    }

    pub(super) fn command(&self, scene: &Scene, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .current_dir(scene.root())
            .args(["homebrew", "verify"])
            .args(args)
            .env_clear()
            .env("PATH", self.shim_dir())
            .env("GITHUB_TOKEN", TOKEN)
            .env("GITHUB_REPOSITORY", &self.repository)
            .env("GITHUB_API_URL", &self.server.api)
            .env("GITHUB_OUTPUT", self.output_file())
            .env("RUNNER_TEMP", self.runner_temp())
            .env("VELNOR_GH_VERSION", GH_VERSION)
            .env("SHIM_LOG", self.root().join("shim.log"))
            .env("SHIM_ATTESTED_DIGEST", COMMIT)
            .env("GIT_LOG", self.root().join("git.log"))
            .env("REAL_GIT", real_git());
        let event = self.event.clone().unwrap_or_else(|| {
            let path = self.root().join("event.json");
            fs::write(&path, event_payload(scene, "feature", &self.repository))
                .unwrap_or_else(|e| unreachable!("{e}"));
            path
        });
        command.env("GITHUB_EVENT_PATH", event);
        command
    }

    pub(super) fn verify(&self, scene: &Scene, gated: &str) -> Output {
        let taps = self.taps();
        let record = self.record();
        self.command(
            scene,
            &[
                &format!("--gated={gated}"),
                "--stage-taps-under",
                &taps.to_string_lossy(),
                "--detect-record",
                &record.to_string_lossy(),
            ],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(super) fn nothing_written(&self) {
        assert!(
            !self.taps().exists(),
            "staged under {}",
            self.taps().display()
        );
        assert!(!self.record().exists(), "record written");
        assert_eq!(self.outputs(), "");
    }
}
