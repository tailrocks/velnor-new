// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::forms::{UNCLASSIFIED, lenient};

#[derive(Debug)]
pub(super) enum Literals {
    Exact(&'static [&'static str]),
    Owned,
    Recorded(&'static [&'static str]),
}

#[derive(Debug)]
pub(super) struct Entry {
    pub(super) path: &'static str,
    pub(super) needle: Option<&'static str>,
    pub(super) literals: Literals,
    pub(super) sites: usize,
    pub(super) reason: &'static str,
}

impl Entry {
    pub(super) fn covers(&self, path: &str, line: &str) -> bool {
        let on_path =
            path == self.path || (self.path.ends_with('/') && path.starts_with(self.path));
        on_path && self.needle.is_none_or(|needle| line.contains(needle))
    }

    pub(super) fn allows(&self, path: &str, value: &str, owned: &str) -> bool {
        match self.literals {
            Literals::Exact(values) => values.contains(&value),
            Literals::Owned => value == owned,
            Literals::Recorded(values) => lenient(path) && values.contains(&value),
        }
    }

    pub(super) fn unanchored_unclassified(&self) -> bool {
        self.needle.is_none()
            && matches!(self.literals, Literals::Exact(values) if values.contains(&UNCLASSIFIED))
    }
}

pub(super) const fn recorded(
    path: &'static str,
    literals: &'static [&'static str],
    sites: usize,
    reason: &'static str,
) -> Entry {
    Entry {
        path,
        needle: None,
        literals: Literals::Recorded(literals),
        sites,
        reason,
    }
}

pub(super) const fn exact(
    path: &'static str,
    needle: Option<&'static str>,
    literals: &'static [&'static str],
    sites: usize,
    reason: &'static str,
) -> Entry {
    Entry {
        path,
        needle,
        literals: Literals::Exact(literals),
        sites,
        reason,
    }
}

pub(super) const fn owned(
    path: &'static str,
    needle: &'static str,
    sites: usize,
    reason: &'static str,
) -> Entry {
    Entry {
        path,
        needle: Some(needle),
        literals: Literals::Owned,
        sites,
        reason,
    }
}

#[derive(Debug)]
pub(super) struct Unscanned {
    pub(super) path: &'static str,
    pub(super) reason: &'static str,
}

impl Unscanned {
    pub(super) fn covers(&self, path: &str) -> bool {
        path == self.path || (self.path.ends_with('/') && path.starts_with(self.path))
    }
}

pub(super) const UNSCANNED: &[Unscanned] = &[
    Unscanned {
        path: "crates/velnor-archive-guard/tests/fixtures/",
        reason: "binary OCI fixture",
    },
    Unscanned {
        path: "crates/velnor-ci/tests/it/data/",
        reason: "binary test data: zip reports and Mach-O samples",
    },
    Unscanned {
        path: "crates/velnor-runner-host/tests/fixtures/",
        reason: "compressed journal fixture",
    },
    Unscanned {
        path: "docs/implemented/evidence/",
        reason: "compressed frozen run evidence",
    },
    Unscanned {
        path: "docs/reviews/",
        reason: "compressed review proof",
    },
    Unscanned {
        path: "qualification/fixtures/submodule",
        reason: "a submodule checkout, not a file",
    },
];

#[derive(Debug)]
pub(super) struct Required {
    pub(super) path: &'static str,
    pub(super) forms: &'static [&'static str],
}

pub(super) const REQUIRED: &[Required] = &[
    Required {
        path: "mise.toml",
        forms: &["mise.toml tool"],
    },
    Required {
        path: "mise.lock",
        forms: &["mise.lock version", "mise.lock specifier"],
    },
    Required {
        path: "rust-toolchain.toml",
        forms: &["rust-toolchain channel"],
    },
    Required {
        path: ".velnor/mise.toml",
        forms: &["mise.toml tool"],
    },
    Required {
        path: ".velnor/mise.lock",
        forms: &["mise.lock version", "mise.lock specifier"],
    },
    Required {
        path: ".velnor/rust-toolchain.toml",
        forms: &["rust-toolchain channel"],
    },
    Required {
        path: ".velnor/workflows.toml",
        forms: &["mbx action toolchain", "mbx action version"],
    },
    Required {
        path: ".github/workflows/qualification.yml",
        forms: &["mbx action toolchain", "mbx action version"],
    },
    Required {
        path: ".github/workflows/release.yml",
        forms: &[
            "RUSTUP_TOOLCHAIN",
            "rustup toolchain install",
            "exec pin",
            "VELNOR_MISE version",
            "VELNOR_MISE specifiers",
        ],
    },
    Required {
        path: "local/docker/velnor-local/Dockerfile",
        forms: &["image tag"],
    },
    Required {
        path: "crates/velnor-local/src/images.rs",
        forms: &["image tag"],
    },
];
