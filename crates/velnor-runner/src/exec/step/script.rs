// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

use uuid::Uuid;

use super::super::spawn::ExecSpec;
use super::{Limits, ProcessSpec, run};
use crate::exec::output::Output;
use crate::exec::shell;
use crate::exec::{ExecError, StepResult};
use crate::job_path::PinnedTemp;

pub(in crate::exec) struct ScriptStep {
    pub(in crate::exec) script: String,
    pub(in crate::exec) shell: String,
    pub(in crate::exec) dir: PathBuf,
    pub(in crate::exec) env: Vec<(String, String)>,
}

pub(in crate::exec) async fn run_script(
    step: &ScriptStep,
    temp: &PinnedTemp,
    limits: &Limits<'_>,
    out: &mut Output<'_>,
    inherit: &[&File],
) -> Result<StepResult, ExecError> {
    if !shell::is_supported(&step.shell) {
        return Err(ExecError::Unsupported(format!("shell {}", step.shell)));
    }
    let name = format!("{}.sh", Uuid::new_v4());
    let path = temp.path(std::ffi::OsStr::new(&name));
    let script = match temp.write_unique_readonly(&name, step.script.as_bytes()) {
        Ok(script) => script,
        Err(source) => {
            let _ = temp.remove(&name);
            return Err(ExecError::io(format!("write {}", path.display()), source));
        }
    };
    let _ = temp.remove(&name);
    #[cfg(target_os = "linux")]
    let fd_path = PathBuf::from(format!("/proc/self/fd/{}", script.as_raw_fd()));
    #[cfg(not(target_os = "linux"))]
    let fd_path = PathBuf::from(format!("/dev/fd/{}", script.as_raw_fd()));
    match shell::command(&step.shell, &fd_path) {
        Some((program, args)) => {
            let mut inherited: Vec<&File> = inherit.to_vec();
            inherited.push(&script);
            let spec = ProcessSpec {
                program: &program,
                args: &args,
                dir: &step.dir,
                env: &step.env,
                isolated: false,
                exec: ExecSpec::direct(),
                inherit: &inherited,
            };
            run(&spec, limits, out).await
        }
        None => Err(ExecError::Unsupported(format!("shell {}", step.shell))),
    }
}
