// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CowError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("destination {path} already exists")]
    DestinationExists { path: PathBuf },
    #[error("{src}: destination {dst} is inside the source tree")]
    DestinationInsideSource { src: PathBuf, dst: PathBuf },
    #[error("{original}; removing the destination also failed: {cleanup}")]
    CleanupFailed {
        original: Box<Self>,
        cleanup: Box<Self>,
    },
    #[error("{path}: reflink is unavailable: {source}")]
    ReflinkUnsupported {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("unsupported file type at {path}")]
    UnsupportedEntry { path: PathBuf },
    #[error("invalid receipt: {message}")]
    InvalidReceipt { message: String },
    #[error("receipt does not match the tree at {path}")]
    ReceiptMismatch { path: PathBuf },
}

impl CowError {
    pub(crate) fn io(path: impl AsRef<Path>, source: impl Into<io::Error>) -> Self {
        Self::Io {
            path: path.as_ref().to_path_buf(),
            source: source.into(),
        }
    }
}
