// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt;

pub const MISE_VERSION: &str = "2026.11.10";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MiseBinary {
    pub version: &'static str,
    /// Highest `lockfile_version` of `mise.lock` this release reads; a newer file fails with
    /// "unsupported lockfile version". A file with no `lockfile_version` is format 0 and is
    /// always read. Source: `CURRENT_LOCKFILE_VERSION` (and, for 2026.12.5, `SKILLS_LOCKFILE_VERSION`)
    /// in `src/lockfile.rs` of jdx/mise at tag `v<version>`.
    pub max_lock_format: u32,
    pub sha256: [(&'static str, &'static str); 4],
}

pub const MISE_BINARIES: &[MiseBinary] = &[
    MiseBinary {
        version: "2026.11.10",
        max_lock_format: 4,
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
        max_lock_format: 5,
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
    MiseBinary {
        version: "2026.12.5",
        max_lock_format: 6,
        sha256: [
            (
                "Linux-ARM64",
                "6a229559d0f862ab0d336bea6878fe969b4833c3ee334506fb1c9b20c65365c6",
            ),
            (
                "Linux-X64",
                "144e9d71401f86e975375a1b466e8ee419f2e0c3f7a5d5d217e436545e1cc624",
            ),
            (
                "macOS-ARM64",
                "77e95271456565d59bd4139a1f8a685ff6edce658e65255c96c2c5d17db4ca03",
            ),
            (
                "macOS-X64",
                "582f71aeba34add163cb8be19e62bc5400ce9cf41ce4b12bee6fec106ebba4e2",
            ),
        ],
    },
];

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

impl MiseBinary {
    #[must_use]
    pub fn sha256_for(&self, platform: &str) -> Option<&'static str> {
        self.sha256
            .iter()
            .find(|(name, _)| *name == platform)
            .map(|(_, digest)| *digest)
    }
}
