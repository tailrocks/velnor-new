// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::publish::{Credential, Https, Transport};
use crate::cli_image_oci::{ImagePushOciArgs, ImageSealArgs};
use crate::error::CiError;

mod flow;

pub struct CopyRun<'a> {
    pub output: Option<PathBuf>,
    pub ghcr: Option<Credential>,
    pub hub: Option<Credential>,
    pub transport: &'a dyn Transport,
}

impl fmt::Debug for CopyRun<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("CopyRun").finish_non_exhaustive()
    }
}

pub fn push_oci_with(args: &ImagePushOciArgs, run: &CopyRun<'_>) -> Result<String, CiError> {
    flow::push(args, run)
}

pub fn seal_with(args: &ImageSealArgs, output: Option<&Path>) -> Result<String, CiError> {
    flow::seal(args, output)
}

fn variable(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn credential(user: &str, secret: &str) -> Option<Credential> {
    Some(Credential {
        username: variable(user)?.into_string().ok()?,
        secret: Zeroizing::new(variable(secret)?.into_string().ok()?),
    })
}

pub(in crate::io) fn push_oci(args: &ImagePushOciArgs) -> Result<String, CiError> {
    let transport = Https::new();
    push_oci_with(
        args,
        &CopyRun {
            output: variable("GITHUB_OUTPUT").map(PathBuf::from),
            ghcr: credential("GITHUB_ACTOR", "GITHUB_TOKEN"),
            hub: credential("VELNOR_HUB_USERNAME", "VELNOR_HUB_TOKEN"),
            transport: &transport,
        },
    )
}

pub(in crate::io) fn seal(args: &ImageSealArgs) -> Result<String, CiError> {
    let output = variable("GITHUB_OUTPUT").map(PathBuf::from);
    seal_with(args, output.as_deref())
}
