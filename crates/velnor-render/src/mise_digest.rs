// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt;

use velnor_model::{HelperRelease, MisePlatform};

use crate::rules::{RenderedJob, Value};
use crate::steps::MISE_VERSION;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiseBinary {
    pub version: &'static str,
    pub sha256: [(&'static str, &'static str); 4],
}

pub const MISE_BINARIES: &[MiseBinary] = &[
    MiseBinary {
        version: "2026.11.10",
        sha256: [
            (
                "Linux-ARM64",
                "86ef275d541c5243cd20b1c0fcd16810e5f3601113d8db09278d0608617a3833",
            ),
            (
                "Linux-X64",
                "b603a4f48563fc379a794d9ea2cf9f709ed276c9141068604cb0c59fa3e674a9",
            ),
            (
                "macOS-ARM64",
                "3f4ba9d21c6f2170048d0870fd98ab287e04730b76a6fc8e83964d59c80eb704",
            ),
            (
                "macOS-X64",
                "7eab8054d301b75dcbd93440ff184bee6864d95799cfdc4a00ce858313b68783",
            ),
        ],
    },
    MiseBinary {
        version: "2026.12.0",
        sha256: [
            (
                "Linux-ARM64",
                "bb784e9341029db819b14cbcd18ab3b9ae3741e3b9d8cd7a1eefcbb3c0a9767e",
            ),
            (
                "Linux-X64",
                "b917962e5d89fb23b9b7ae313bcae836b8270f52a8627b2c62451bb36db0615c",
            ),
            (
                "macOS-ARM64",
                "0236d4bd4865644b7979679e3c930c45ff8b548635b8d68da07f2e2c282afabd",
            ),
            (
                "macOS-X64",
                "da4db397510e1845d1649798c327475a94e8fac0424a6e02d1841362161cf571",
            ),
        ],
    },
];

const NO_DIGEST: &str = "no-mise-digest-for-this-runner";

const fn same(left: &str, right: &str) -> bool {
    let (left, right) = (left.as_bytes(), right.as_bytes());
    if left.len() != right.len() {
        return false;
    }
    let mut index = 0;
    while index < left.len() {
        if left[index] != right[index] {
            return false;
        }
        index += 1;
    }
    true
}

const fn index_of(version: &str) -> usize {
    let mut index = 0;
    while index < MISE_BINARIES.len() {
        if same(MISE_BINARIES[index].version, version) {
            return index;
        }
        index += 1;
    }
    assert!(
        index < MISE_BINARIES.len(),
        "MISE_VERSION has no row in MISE_BINARIES"
    );
    index
}

const DEFAULT_BINARY: &MiseBinary = &MISE_BINARIES[index_of(MISE_VERSION)];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownMiseVersion(pub String);

impl fmt::Display for UnknownMiseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "mise {} has no known binary digest; add its row to MISE_BINARIES",
            self.0
        )
    }
}

impl Error for UnknownMiseVersion {}

pub fn mise_binary(version: &str) -> Result<&'static MiseBinary, UnknownMiseVersion> {
    MISE_BINARIES
        .iter()
        .find(|binary| binary.version == version)
        .ok_or_else(|| UnknownMiseVersion(version.to_owned()))
}

pub fn mise_sha256_input(version: &str) -> Result<Value, UnknownMiseVersion> {
    mise_binary(version).map(selecting)
}

pub(crate) fn pinned_sha256() -> Value {
    selecting(DEFAULT_BINARY)
}

fn selecting(binary: &MiseBinary) -> Value {
    let chain: String = binary
        .sha256
        .iter()
        .filter(|(platform, _)| !platform.starts_with("Linux"))
        .filter_map(|(platform, digest)| {
            let (os, arch) = platform.split_once('-')?;
            Some(format!(
                "runner.os == '{os}' && runner.arch == '{arch}' && '{digest}' || "
            ))
        })
        .collect();
    Value::Expr(format!(
        "${{{{ runner.os != 'Windows' && runner.os != 'Linux' && ({chain}'{NO_DIGEST}') || '' }}}}"
    ))
}

// helper-gate: first in tools-v0.1.112 via 106a05c994
const CASE_INSENSITIVE_LABEL_HELPER: (u64, u64, u64) = (0, 1, 112);

pub(crate) fn pin_to_runner_platform(
    mut job: RenderedJob,
    helper: Option<&HelperRelease>,
    mise: Option<&MiseBinary>,
) -> RenderedJob {
    let case_insensitive =
        helper.is_some_and(|release| release.version().at_least(CASE_INSENSITIVE_LABEL_HELPER));
    let binary = mise.unwrap_or(DEFAULT_BINARY);
    let digest = runner_platform(&job, case_insensitive).and_then(|platform| {
        binary
            .sha256
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&platform))
    });
    let sha256 = digest.map_or_else(
        || selecting(binary),
        |(_, digest)| Value::Text((*digest).to_owned()),
    );
    replace_inputs(&mut job, binary, &sha256);
    job
}

pub(crate) fn select_for_job(job: &mut RenderedJob, binary: &MiseBinary) {
    replace_inputs(job, binary, &selecting(binary));
}

fn replace_inputs(job: &mut RenderedJob, binary: &MiseBinary, sha256: &Value) {
    let fallback = pinned_sha256();
    for step in job.steps.iter_mut().filter(|step| {
        step.uses
            .as_deref()
            .is_some_and(|uses| uses.split('@').next() == Some(crate::rules::MISE_ACTION))
            && step
                .with
                .iter()
                .any(|(key, value)| key == "sha256" && *value == fallback)
    }) {
        for (key, value) in &mut step.with {
            match key.as_str() {
                "version" => *value = Value::Text(binary.version.to_owned()),
                "sha256" => *value = sha256.clone(),
                _ => {}
            }
        }
    }
}

fn runner_platform(job: &RenderedJob, case_insensitive: bool) -> Option<String> {
    if job.runs_on_axis.is_some() || job.fork_runner.is_some() {
        return None;
    }
    plain_label_platform(&job.runs_on, case_insensitive)
}

fn plain_label_platform(label: &str, case_insensitive: bool) -> Option<String> {
    label
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
        .then_some(())?;
    let platform = MisePlatform::runner(label)?;
    let ubuntu = if case_insensitive {
        label.to_ascii_lowercase().starts_with("ubuntu-")
    } else {
        label.starts_with("ubuntu-")
    };
    (!platform.matches("linux") || ubuntu).then(|| platform.lock_key())
}
