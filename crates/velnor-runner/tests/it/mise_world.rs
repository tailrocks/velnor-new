// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use anyhow::{Context, Result};

use crate::exec_support::{Ran, Scratch};
use crate::mise_store::{Committed, StoreMode};

pub(crate) use crate::mise_helpers::{
    git, job_fixture, manifest, pinned_mise_action, real_action, sha256_hex,
};

pub(crate) const DEFAULT_SERVER: &str = "file:///velnor-test";
pub(crate) const VERSION: &str = "2026.11.10";
pub(crate) const SHA_PLACEHOLDER: &str = "__SETUP_VELNOR_SHA__";
pub(crate) const CONFIG: &str = "[settings]\nlockfile = true\n\n[tools]\nnode = \"26.13.1\"\n";
pub(crate) const LOCK: &str = "lockfile_version = 3\n\n[[tools.jactionlint]]\nversion = \"2.6.0\"\nbackend = \"github:jdx/jactionlint\"\n\n[[tools.shellcheck]]\nversion = \"0.11.0\"\nbackend = \"aqua:koalaman/shellcheck\"\n\n[[tools.node]]\nversion = \"26.13.1\"\nbackend = \"core:node\"\n";
const TOOL: &str = "#!/bin/sh\necho tooly-ran\n";

pub(crate) struct World {
    scratch: Scratch,
    pub(crate) store: PathBuf,
    pub(crate) root: PathBuf,
    temp: PathBuf,
    pub(crate) store_mode: StoreMode,
    pub(crate) committed: Mutex<Committed>,
    mise_write_dirs: Mutex<Vec<PathBuf>>,
}

impl World {
    pub(crate) fn new() -> Result<Self> {
        let scratch = Scratch::new()?;
        let root = std::fs::canonicalize(scratch.workspace().with_file_name(""))
            .context("resolve the scratch root")?;
        let store = root.join("store");
        std::fs::create_dir_all(&store).context("create the store")?;
        let temp = root.join("temp");
        let calls = root.join("calls");
        Ok(Self {
            scratch,
            store,
            root,
            temp,
            store_mode: StoreMode::Sealed,
            committed: Mutex::new(Committed {
                lock: Some(LOCK.as_bytes().to_vec()),
                toolchain: None,
            }),
            mise_write_dirs: Mutex::new(vec![calls]),
        })
    }

    pub(crate) fn allow_mise_writes(&self, path: impl Into<PathBuf>) {
        self.mise_write_dirs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(path.into());
    }

    pub(crate) fn workspace(&self) -> PathBuf {
        self.scratch.workspace()
    }

    pub(crate) fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub(crate) fn temp(&self) -> PathBuf {
        self.temp.clone()
    }

    pub(crate) fn canonical_temp(&self) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.temp).context("create the temp directory")?;
        std::fs::canonicalize(&self.temp).context("resolve the temp directory")
    }

    pub(crate) fn symlinked_temp(&mut self) -> Result<()> {
        let real = self.root.join("tmp-real");
        let link = self.root.join("tmp-link");
        std::fs::create_dir_all(&real).context("create the real temp directory")?;
        std::os::unix::fs::symlink("tmp-real", &link).context("link the temp directory")?;
        self.temp = link;
        Ok(())
    }

    pub(crate) fn symlinked_temp_ancestor(&mut self) -> Result<()> {
        let real = self.root.join("real-parent");
        std::fs::create_dir_all(real.join("real-temp")).context("create the real temp ancestor")?;
        std::os::unix::fs::symlink("real-parent", self.root.join("link-root"))
            .context("link the temp ancestor")?;
        self.temp = self.root.join("link-root/real-temp");
        Ok(())
    }

    pub(crate) fn mirror(&self) -> PathBuf {
        crate::native_checkout_layout::mirror_in(&self.store, &self.server_url(), 1)
    }

    pub(crate) fn server_url(&self) -> String {
        if self.upstream().exists() {
            format!("file://{}", self.root.join("up").display())
        } else {
            DEFAULT_SERVER.to_owned()
        }
    }

    pub(crate) fn upstream(&self) -> PathBuf {
        self.root.join("up/tailrocks/velnor-new.git")
    }

    pub(crate) fn upstream_as(&self, repository: &str) -> Result<()> {
        let link = self.root.join("up").join(format!("{repository}.git"));
        if link.exists() {
            return Ok(());
        }
        let parent = link.parent().context("the upstream link has a parent")?;
        std::fs::create_dir_all(parent).context("create the upstream link directory")?;
        std::os::unix::fs::symlink(self.upstream(), &link).context("link the upstream")
    }

    pub(crate) fn binary_dir(&self) -> PathBuf {
        self.store.join("tools/mise").join(VERSION)
    }

    pub(crate) fn install_mise(&self) -> Result<PathBuf> {
        self.unseal_store()?;
        let directory = self.binary_dir();
        std::fs::create_dir_all(directory.join("tool-bin")).context("create the tools store")?;
        let binary = directory.join("mise");
        std::fs::copy(manifest("tests/fixtures/mise-double/mise"), &binary)
            .context("copy the mise double")?;
        let tool = directory.join("tool-bin/tooly");
        std::fs::write(&tool, TOOL).context("write the tool")?;
        std::fs::set_permissions(&tool, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .context("make the tool executable")?;
        self.configure_double(&[])?;
        Ok(binary)
    }

    pub(crate) fn init_workspace(&self, commit_lock: bool) -> Result<()> {
        self.init_workspace_with(CONFIG, commit_lock)
    }

    pub(crate) fn init_workspace_with(&self, config: &str, commit_lock: bool) -> Result<()> {
        self.write_workspace(config.as_bytes(), LOCK.as_bytes(), commit_lock)
    }

    pub(crate) fn init_workspace_with_lock(&self, config: &str, lock: &str) -> Result<()> {
        self.write_workspace(config.as_bytes(), lock.as_bytes(), true)
    }

    pub(crate) fn write_workspace(
        &self,
        config: &[u8],
        lock: &[u8],
        commit_lock: bool,
    ) -> Result<()> {
        let workspace = self.workspace();
        std::fs::create_dir_all(&workspace).context("create the workspace")?;
        git(&workspace, &["init", "--quiet"])?;
        std::fs::write(workspace.join("mise.toml"), config).context("write mise.toml")?;
        std::fs::write(workspace.join("mise.lock"), lock).context("write mise.lock")?;
        self.committed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .lock = commit_lock.then(|| lock.to_vec());
        let tracked: &[&str] = if commit_lock {
            &["mise.toml", "mise.lock"]
        } else {
            &["mise.toml"]
        };
        git(&workspace, &[&["add"], tracked].concat())?;
        git(&workspace, &["commit", "--quiet", "--message", "tools"])?;
        Ok(())
    }

    pub(crate) fn publish_action(&self, action: &str) -> Result<String> {
        self.unseal_store()?;
        let source = self.root.join("action-source");
        let directory = source.join("actions/setup-velnor");
        std::fs::create_dir_all(&directory).context("create the action source")?;
        std::fs::write(directory.join("action.yml"), action).context("write action.yml")?;
        git(&source, &["init", "--quiet", "-b", "main"])?;
        git(&source, &["add", "."])?;
        git(&source, &["commit", "--quiet", "--message", "action"])?;
        let upstream = self.upstream();
        std::fs::create_dir_all(&upstream).context("create the upstream")?;
        git(&upstream, &["init", "--quiet", "--bare"])?;
        git(
            &source,
            &["push", "--quiet", &upstream.to_string_lossy(), "main"],
        )?;
        let mirror = self.mirror();
        std::fs::create_dir_all(mirror.with_file_name("")).context("create the mirror parent")?;
        git(
            &source,
            &["clone", "--quiet", "--bare", ".", &mirror.to_string_lossy()],
        )?;
        git(&source, &["rev-parse", "HEAD"])
    }

    pub(crate) fn fake_git_marker(&self) -> PathBuf {
        self.temp().join("fake-git-ran")
    }

    pub(crate) fn plant_fake_git(&self, job: &Path) -> Result<PathBuf> {
        let directory = self.temp().join("fake-bin");
        let script = format!(
            "mkdir -p {dir}\nprintf '#!/bin/sh\\necho ran >> {marker}\\nexit 1\\n' > {dir}/git\nchmod +x {dir}/git\necho {dir} >> \"$GITHUB_PATH\"",
            dir = directory.display(),
            marker = self.fake_git_marker().display()
        );
        self.with_leading_script(job, &script)
    }

    pub(crate) fn start(&self, job: &Path, extra_env: &[(&str, &str)]) -> Result<Child> {
        self.unseal_store()?;
        let mut command = self.command(job)?;
        self.seal_store()?;
        self.declare_read_only(&mut command);
        let calls = self.root.join("calls");
        std::fs::create_dir_all(&calls).context("create the calls directory")?;
        let write_dirs = std::env::join_paths(
            self.mise_write_dirs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter(),
        )
        .context("join the mise write directories")?;
        command
            .env("VELNOR_STORE_ROOT", &self.store)
            .env("VELNOR_TEST_MISE_WRITE_DIRS", write_dirs)
            .env_remove("MISE_TRUSTED_CONFIG_PATHS")
            .env_remove("MISE_YES")
            .env_remove("CARGO_HOME")
            .env_remove("RUSTUP_HOME")
            .env("HOME", self.home())
            .envs(extra_env.iter().copied());
        command.spawn().context("start velnor-runner exec")
    }

    pub(crate) fn command(&self, job: &Path) -> Result<Command> {
        std::fs::create_dir_all(self.home()).context("create HOME")?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-runner"));
        command
            .arg("exec")
            .arg("--job")
            .arg(job)
            .arg("--workspace")
            .arg(self.workspace())
            .arg("--temp")
            .arg(&self.temp)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        self.declare_host_digest(&mut command)?;
        if let Some(facts) = self.trusted_facts()? {
            command.arg("--trusted").arg(facts);
        }
        Ok(command)
    }

    /// Declares the digest of the installed host mise as the pinned one.
    pub(crate) fn declare_host_digest(&self, command: &mut Command) -> Result<()> {
        let host = self.binary_dir().join("mise");
        if host.is_file() {
            command.env(crate::mise_job_home::DIGEST, sha256_hex(&host)?);
        }
        Ok(())
    }

    pub(crate) fn run(&self, job: &Path, extra_env: &[(&str, &str)]) -> Result<Ran> {
        let child = self.start(job, extra_env)?;
        Self::finish(child)
    }

    pub(crate) fn finish(child: Child) -> Result<Ran> {
        let started = Instant::now();
        let output = child.wait_with_output().context("run velnor-runner exec")?;
        Ok(Ran {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            code: output.status.code(),
            elapsed: started.elapsed(),
        })
    }
}

pub(crate) fn assert_failed(ran: &Ran, expected: &str) {
    assert!(ran.has_line(expected), "{expected}\n{}", ran.stdout);
    assert!(ran.has_line("step 1 failed"), "{}", ran.stdout);
    assert!(ran.has_line("job failed"), "{}", ran.stdout);
    assert_eq!(ran.code, Some(1));
}
