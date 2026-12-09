// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const REGISTRY: &[(&str, &[&str])] = &[
    ("bun", &["core:bun"]),
    ("node", &["core:node"]),
    ("python", &["core:python"]),
    ("rust", &["core:rust"]),
    ("zig", &["core:zig"]),
    ("go", &["core:go"]),
    ("hk", &["packslip:github.com/jdx/hk", "aqua:jdx/hk"]),
    (
        "cargo-binstall",
        &["aqua:cargo-bins/cargo-binstall", "cargo:cargo-binstall"],
    ),
    (
        "jactionlint",
        &[
            "packslip:github.com/jdx/jactionlint",
            "aqua:jdx/jactionlint",
            "github:jdx/jactionlint",
        ],
    ),
    (
        "shellcheck",
        &["aqua:koalaman/shellcheck", "asdf:luizm/asdf-shellcheck"],
    ),
    ("minisign", &["aqua:jedisct1/minisign"]),
    ("kingfisher", &["github:mongodb/kingfisher"]),
    (
        "betterleaks",
        &[
            "aqua:betterleaks/betterleaks",
            "github:betterleaks/betterleaks",
        ],
    ),
    (
        "gitleaks",
        &["aqua:gitleaks/gitleaks", "asdf:jmcvetta/asdf-gitleaks"],
    ),
    ("rumdl", &["aqua:rvben/rumdl", "github:rvben/rumdl"]),
    ("cargo-deny", &["aqua:EmbarkStudios/cargo-deny"]),
    (
        "opentofu",
        &["aqua:opentofu/opentofu", "asdf:virtualroot/asdf-opentofu"],
    ),
    (
        "uv",
        &[
            "aqua:astral-sh/uv",
            "asdf:asdf-community/asdf-uv",
            "pypi:uv",
        ],
    ),
    (
        "mr-boxington",
        &[
            "packslip:github.com/jdx/mr-boxington",
            "github:jdx/mr-boxington",
        ],
    ),
];

pub(super) fn backends(short: &str) -> Option<&'static [&'static str]> {
    REGISTRY
        .iter()
        .find(|(name, _)| *name == short)
        .map(|(_, listed)| *listed)
}
