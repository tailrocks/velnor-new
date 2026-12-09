// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;
use std::path::{Path, PathBuf};

use super::publish::{Credential, Transport};
use crate::cli_image_oci::{ImagePushOciArgs, ImageSealArgs};
use crate::error::CiError;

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

pub fn push_oci_with(_args: &ImagePushOciArgs, _run: &CopyRun<'_>) -> Result<String, CiError> {
    Err(CiError::new("not implemented"))
}

pub fn seal_with(_args: &ImageSealArgs, _output: Option<&Path>) -> Result<String, CiError> {
    Err(CiError::new("not implemented"))
}

pub(in crate::io) fn push_oci(_args: &ImagePushOciArgs) -> Result<String, CiError> {
    Err(CiError::new("not implemented"))
}

pub(in crate::io) fn seal(_args: &ImageSealArgs) -> Result<String, CiError> {
    Err(CiError::new("not implemented"))
}
