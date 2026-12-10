// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Historical,
    OwnedTool,
}

#[derive(Debug)]
pub(super) struct Entry {
    pub(super) path: &'static str,
    pub(super) needle: Option<&'static str>,
    pub(super) kind: Kind,
    pub(super) sites: usize,
    pub(super) reason: &'static str,
}

impl Entry {
    pub(super) fn covers(&self, path: &str, line: &str) -> bool {
        let on_path =
            path == self.path || (self.path.ends_with('/') && path.starts_with(self.path));
        on_path && self.needle.is_none_or(|needle| line.contains(needle))
    }
}

pub(super) const fn historical(path: &'static str, sites: usize, reason: &'static str) -> Entry {
    Entry {
        path,
        needle: None,
        kind: Kind::Historical,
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
        kind: Kind::OwnedTool,
        sites,
        reason,
    }
}

const FIXTURE: &str = "a fixture or test that feeds an arbitrary toolchain to the code under test";
const INDIRECT: &str = "runs a toolchain named by a variable that its caller resolves from mise.toml, which this test checks";
const OWNED: &str = "the owned-tool build tuple recorded in [exemptions.owned-tool-bootstrap]";

pub(super) const ENTRIES: &[Entry] = &[
    historical(
        "crates/velnor-ci/tests/it/data/timings/",
        57,
        "recorded run logs of 1.99.1 runs, replayed as parser input",
    ),
    historical("crates/velnor-ci/tests/it/fetch_anonymous.rs", 1, FIXTURE),
    historical("crates/velnor-ci/tests/it/fetch_real_cargo.rs", 3, FIXTURE),
    historical("crates/velnor-ci/tests/it/fetch_server.rs", 1, FIXTURE),
    historical("crates/velnor-ci/tests/it/fetch_unpinned.rs", 1, FIXTURE),
    historical(
        "crates/velnor-ci/tests/it/io_pin_sites/fail_closed.rs",
        6,
        FIXTURE,
    ),
    historical(
        "crates/velnor-ci/tests/it/io_pin_sites/scanner.rs",
        21,
        FIXTURE,
    ),
    historical(
        "crates/velnor-gen/tests/it/private_sources_handoff.rs",
        1,
        FIXTURE,
    ),
    historical(
        "crates/velnor-gen/tests/it/release_build_pins.rs",
        4,
        FIXTURE,
    ),
    historical("crates/velnor-gen/tests/it/release_fixture.rs", 4, FIXTURE),
    historical(
        "crates/velnor-gen/tests/it/release_zigbuild_tools.rs",
        2,
        FIXTURE,
    ),
    historical(
        "generator/samples/velnor-new/view/crates/velnor-ci/tests/it/fetch_server.rs",
        1,
        "snapshot copy of crates/velnor-ci/tests/it/fetch_server.rs",
    ),
    historical(
        "docs/implemented/evidence/",
        138,
        "frozen run evidence quotes the pins of the day it was taken",
    ),
    historical(
        "docs/research/",
        82,
        "research records quote the pins of the experiment they describe",
    ),
    historical(
        "docs/reviews/",
        11,
        "review records quote the pins of the change they reviewed",
    ),
    historical(
        "docs/implemented/cache-measurements.md",
        1,
        "a measurement record of one dated run",
    ),
    historical("images/resource-probe/build-image.sh", 1, INDIRECT),
    historical("qualification/mbx-cache-roundtrip.sh", 3, INDIRECT),
    historical("qualification/stable-sources.sh", 1, INDIRECT),
    historical(
        "scripts/generator-release/stable-source-consumer.sh",
        1,
        INDIRECT,
    ),
    historical("scripts/test_owned_tool_build.py", 7, FIXTURE),
    historical(
        "scripts/test_owned_tool_qualification_evidence.py",
        2,
        FIXTURE,
    ),
    historical("scripts/test_qualify_owned_tool.py", 2, FIXTURE),
    historical(
        "scripts/owned_tool_publication_test_fixtures.py",
        1,
        FIXTURE,
    ),
    owned(
        "scripts/owned_tool_source.py",
        "BOOTSTRAP = [\"rust@",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_tool_source.py",
        "OFFICIAL_MBX_VERSION = \"",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_tool_source.py",
        "mr-boxington/releases/download/v1.31.0/",
        3,
        OWNED,
    ),
    owned(
        "scripts/build-owned-tool.py",
        "lines.get(\"release\")",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_tool_qualification_evidence.py",
        ".get(\"release\") ==",
        1,
        OWNED,
    ),
    owned(
        "scripts/owned_mise_qualification.py",
        "printf \"rustc ",
        1,
        OWNED,
    ),
    owned("scripts/owned_mise_qualification.py", "\"rust@", 2, OWNED),
];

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
