// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::{Command, Stdio};

use crate::cli::CheckMachoArgs;
use crate::error::CiError;
use crate::escape::inert;
use crate::macho::{Expectation, MachoError, check, host_runnable, physical_host_arch};

const FILE_LIMIT: u64 = 512 * 1024 * 1024;
const SW_VERS: &str = "/usr/bin/sw_vers";
const UNAME: &str = "/usr/bin/uname";
const SYSCTL: &str = "/usr/sbin/sysctl";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFacts {
    pub uname_arch: String,
    pub arm64_capable: Option<String>,
    pub os_version: String,
}

fn host_tool(program: &str, arguments: &[&str]) -> Result<String, MachoError> {
    let output = Command::new(program)
        .args(arguments)
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .ok_or(MachoError::HostVersion)?;
    let text = String::from_utf8(output.stdout).map_err(|_| MachoError::HostVersion)?;
    Ok(text.strip_suffix('\n').unwrap_or(&text).to_owned())
}

fn read_host() -> Result<HostFacts, MachoError> {
    Ok(HostFacts {
        uname_arch: host_tool(UNAME, &["-m"])?,
        arm64_capable: host_tool(SYSCTL, &["-n", "hw.optional.arm64"]).ok(),
        os_version: host_tool(SW_VERS, &["-productVersion"])?,
    })
}

pub(super) fn run_check_macho(args: &CheckMachoArgs) -> Result<String, CiError> {
    let outputs = std::env::var_os(super::OUTPUT_VARIABLE).filter(|file| !file.is_empty());
    check_macho_with(args, read_host, outputs.as_deref().map(Path::new))
}

pub fn check_macho_with(
    args: &CheckMachoArgs,
    read_host: impl FnOnce() -> Result<HostFacts, MachoError>,
    outputs: Option<&Path>,
) -> Result<String, CiError> {
    let shown = inert(&args.file.to_string_lossy());
    let file = super::open_regular(&args.file)
        .ok_or_else(|| CiError::new(format!("cannot read {shown}: not a regular file")))?;
    let bytes = super::read_limited(file, FILE_LIMIT)?;
    let report = check(
        &bytes,
        &Expectation {
            arch: args.arch,
            max_minos: args.deployment_target,
        },
    )?;
    if args.report_host_runnable {
        let host = read_host()?;
        let runnable = host_runnable(
            report.arch,
            report.minos,
            physical_host_arch(&host.uname_arch, host.arm64_capable.as_deref()),
            &host.os_version,
        )?;
        if let Some(file) = outputs {
            super::append_file(file, &format!("host_runnable={runnable}\n"))?;
        }
    }
    let signed = report.signed_pages.map_or_else(
        || "unsigned".to_owned(),
        |pages| format!("signed pages {pages}"),
    );
    Ok(format!(
        "ok: {shown}: {}, minos {}, {signed}\n",
        report.arch, report.minos
    ))
}
