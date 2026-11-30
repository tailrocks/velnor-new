// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::cli::CheckMachoArgs;
use crate::error::CiError;
use crate::macho::{self, Expectation, MachoError};

const FILE_LIMIT: u64 = 512 * 1024 * 1024;

pub(super) fn run_check_macho(args: &CheckMachoArgs) -> Result<String, CiError> {
    let file = super::open_regular(&args.file)
        .ok_or_else(|| CiError::new(format!("cannot read regular file {}", args.file.display())))?;
    let bytes = super::read_limited(file, FILE_LIMIT)
        .map_err(|error| error.context(&format!("cannot read {}", args.file.display())))?;
    let report = macho::check(
        &bytes,
        &Expectation {
            arch: args.arch,
            max_minos: args.deployment_target,
        },
    )
    .map_err(|error| CiError::new(error.to_string()))?;

    if args.report_host_runnable {
        let version = host_value("/usr/bin/sw_vers", "-productVersion")?;
        let arch = host_value("/usr/bin/uname", "-m")?;
        let runnable = macho::host_runnable(report.arch, report.minos, &arch, &version)
            .map_err(|error| CiError::new(error.to_string()))?;
        super::append_outputs(&format!("host_runnable={runnable}\n"))?;
    }

    let signature = report.signed_pages.map_or_else(
        || "unsigned".to_owned(),
        |pages| format!("signed pages {pages}"),
    );
    Ok(format!(
        "ok: {}: {}, minos {}, {signature}\n",
        crate::escape::inert(&args.file.to_string_lossy()),
        report.arch,
        report.minos,
    ))
}

fn host_value(path: &str, arg: &str) -> Result<String, CiError> {
    let error = || CiError::new(MachoError::HostVersion.to_string());
    let output = std::process::Command::new(path)
        .arg(arg)
        .env_clear()
        .output()
        .map_err(|_| error())?;
    parse_host_output(output.status.success(), &output.stdout).map(str::to_owned)
}

fn parse_host_output(success: bool, stdout: &[u8]) -> Result<&str, CiError> {
    let error = || CiError::new(MachoError::HostVersion.to_string());
    if !success {
        return Err(error());
    }
    let value = std::str::from_utf8(stdout)
        .map_err(|_| error())?
        .trim_end_matches('\n');
    if value.is_empty() {
        return Err(error());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::parse_host_output;

    #[test]
    fn host_output_requires_successful_readable_nonempty_output() {
        assert_eq!(parse_host_output(true, b"arm64\n").ok(), Some("arm64"));
        for (success, bytes) in [
            (false, &b"arm64\n"[..]),
            (true, &b"\xff"[..]),
            (true, &b"\n"[..]),
        ] {
            assert!(parse_host_output(success, bytes).is_err());
        }
    }
}
