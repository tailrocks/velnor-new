// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub const IMAGE_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
pub const IMAGE_INDEX: &str = "application/vnd.oci.image.index.v1+json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Manifest {
    Image,
    Index,
}

impl Manifest {
    #[must_use]
    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Image => IMAGE_MANIFEST,
            Self::Index => IMAGE_INDEX,
        }
    }
}
