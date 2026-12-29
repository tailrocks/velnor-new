// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
#[cfg(target_os = "linux")]
use std::os::fd::AsRawFd;
use std::path::PathBuf;

use super::isolation::Isolation;
use super::source::Install;
use super::store::{self, JobStore, VerifiedBinary};
use crate::exec::{ExecError, ExecSpec, JobCancel, ProcessOutcome, StepContext};

pub(super) struct Mise {
    program: String,
    cwd: PathBuf,
    env: Vec<(String, String)>,
    inherited_path: String,
    store: Option<JobStore>,
    shims: PathBuf,
    allowed_binaries: Vec<PathBuf>,
    #[cfg(target_os = "linux")]
    write_dirs: Vec<PathBuf>,
}

impl Mise {
    pub(super) fn new(install: &Install, isolation: &Isolation, store: Option<JobStore>) -> Self {
        let env = isolation.env(&install.store);
        let inherited_path = env
            .iter()
            .find(|(name, _)| name == "PATH")
            .map_or_default(|(_, value)| value.clone());
        let mut allowed_binaries = vec![install.binary.clone()];
        if let Ok(real) = std::fs::canonicalize(&install.binary)
            && real != install.binary
        {
            allowed_binaries.push(real);
        }
        let shims = install.store.shims.clone();
        #[cfg(target_os = "linux")]
        let write_dirs = {
            let mut directories = isolation.write_dirs().to_vec();
            directories.push(shims.clone());
            if let Some(store) = &store {
                directories.extend(store.write_roots().iter().cloned());
            }
            #[cfg(feature = "test-support")]
            if let Some(extra) = std::env::var_os("VELNOR_TEST_MISE_WRITE_DIRS") {
                directories.extend(std::env::split_paths(&extra));
            }
            directories
        };
        Self {
            program: install.binary.to_string_lossy().into_owned(),
            cwd: isolation.config_dir(),
            env,
            inherited_path,
            store,
            shims,
            allowed_binaries,
            #[cfg(target_os = "linux")]
            write_dirs,
        }
    }

    pub(super) fn inherited_path(&self) -> &str {
        &self.inherited_path
    }

    pub(super) async fn guard(&self, cancel: Option<&JobCancel>) -> Result<(), ExecError> {
        match &self.store {
            Some(store) => store.refuse_escapes(cancel).await,
            None => store::validate_shims(&self.shims, self.allowed_binaries.clone(), cancel).await,
        }
    }

    pub(super) async fn verify_binary(&self) -> Result<(), ExecError> {
        self.prepare().await.map(drop)
    }

    async fn prepare(&self) -> Result<Option<VerifiedBinary>, ExecError> {
        match &self.store {
            Some(store) => store.confirm().await.map(Some),
            None => Ok(None),
        }
    }

    #[cfg(target_os = "linux")]
    fn exec_for<'a>(
        &'a self,
        verified: Option<&'a VerifiedBinary>,
        target: &'a str,
    ) -> ExecSpec<'a> {
        ExecSpec::Confined {
            command: target,
            arg0: &self.program,
            held: verified.map(VerifiedBinary::fd),
            write_dirs: &self.write_dirs,
        }
    }

    #[cfg(target_os = "linux")]
    fn target(&self, verified: Option<&VerifiedBinary>) -> String {
        match verified {
            Some(verified) => format!("/proc/self/fd/{}", verified.fd().as_raw_fd()),
            None => self.program.clone(),
        }
    }

    async fn spawn(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
        verified: Option<&VerifiedBinary>,
    ) -> Result<String, ExecError> {
        let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        #[cfg(target_os = "linux")]
        let target = self.target(verified);
        #[cfg(target_os = "linux")]
        let exec = self.exec_for(verified, &target);
        #[cfg(not(target_os = "linux"))]
        let exec = {
            let _ = verified;
            ExecSpec::direct()
        };
        #[cfg(feature = "test-support")]
        let swap = Swap::arm(&self.program)?;
        let result = ctx
            .capture_bytes((&self.program, &words, &self.cwd, &self.env), exec, false)
            .await;
        #[cfg(feature = "test-support")]
        if let Some(swap) = swap {
            swap.restore()?;
        }
        let bytes = result?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(super) async fn capture(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
    ) -> Result<String, ExecError> {
        let verified = self.prepare().await?;
        self.spawn(ctx, args, verified.as_ref()).await
    }

    pub(super) async fn attempt(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
    ) -> Result<Option<String>, ExecError> {
        let verified = self.prepare().await?;
        match self.spawn(ctx, args, verified.as_ref()).await {
            Ok(text) => Ok(Some(text)),
            Err(ExecError::Cancelled) => Err(ExecError::Cancelled),
            Err(_) => Ok(None),
        }
    }

    pub(super) async fn json(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[&str],
    ) -> Result<BTreeMap<String, String>, ExecError> {
        let output = self.capture(ctx, args).await?;
        let values: BTreeMap<String, serde_json::Value> =
            serde_json::from_str(&output).map_err(|error| {
                ExecError::Invalid(format!("mise {} output: {error}", args.join(" ")))
            })?;
        Ok(values
            .into_iter()
            .filter_map(|(name, value)| {
                let value = value.as_str()?;
                Some((name, value.to_owned()))
            })
            .collect())
    }

    pub(super) async fn run(
        &self,
        ctx: &mut StepContext<'_>,
        args: &[String],
    ) -> Result<ProcessOutcome, ExecError> {
        let verified = self.prepare().await?;
        #[cfg(target_os = "linux")]
        let target = self.target(verified.as_ref());
        #[cfg(target_os = "linux")]
        let exec = self.exec_for(verified.as_ref(), &target);
        #[cfg(not(target_os = "linux"))]
        let exec = {
            let _ = verified;
            ExecSpec::direct()
        };
        #[cfg(feature = "test-support")]
        let swap = Swap::arm(&self.program)?;
        let spec = (
            self.program.as_str(),
            args,
            self.cwd.as_path(),
            self.env.as_slice(),
        );
        let result = ctx.run_exact(spec, exec, false).await;
        #[cfg(feature = "test-support")]
        if let Some(swap) = swap {
            swap.restore()?;
        }
        result
    }
}

#[cfg(feature = "test-support")]
struct Swap {
    program: PathBuf,
    moved: PathBuf,
    done: bool,
}

#[cfg(feature = "test-support")]
impl Swap {
    fn arm(program: &str) -> Result<Option<Self>, ExecError> {
        let Some(decoy) = std::env::var_os("VELNOR_TEST_MISE_SWAP_BINARY_TO") else {
            return Ok(None);
        };
        let program = PathBuf::from(program);
        let moved = program.with_extension("verified");
        std::fs::rename(&program, &moved).map_err(|source| {
            ExecError::io(
                format!("move {} for the binary swap test", program.display()),
                source,
            )
        })?;
        if let Err(source) = std::fs::copy(&decoy, &program) {
            let _ = std::fs::rename(&moved, &program);
            return Err(ExecError::io(
                format!("plant {} for the binary swap test", program.display()),
                source,
            ));
        }
        Ok(Some(Self {
            program,
            moved,
            done: false,
        }))
    }

    fn restore(mut self) -> Result<(), ExecError> {
        std::fs::remove_file(&self.program).map_err(|source| {
            ExecError::io(
                format!(
                    "remove {} after the binary swap test",
                    self.program.display()
                ),
                source,
            )
        })?;
        std::fs::rename(&self.moved, &self.program).map_err(|source| {
            ExecError::io(
                format!(
                    "restore {} after the binary swap test",
                    self.program.display()
                ),
                source,
            )
        })?;
        self.done = true;
        Ok(())
    }
}

#[cfg(feature = "test-support")]
impl Drop for Swap {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.program);
            let _ = std::fs::rename(&self.moved, &self.program);
        }
    }
}
