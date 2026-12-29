// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

const REGISTRY: &[(&str, &[&str])] = &[
    ("bun", &["core:bun"]),
    ("node", &["core:node"]),
    ("python", &["core:python"]),
    ("rust", &["core:rust"]),
    ("zig", &["core:zig"]),
    ("go", &["core:go"]),
    (
        "aqua:nextest-rs/nextest/cargo-nextest",
        &["aqua:nextest-rs/nextest/cargo-nextest"],
    ),
    (
        "aqua:release-plz/release-plz",
        &["aqua:release-plz/release-plz"],
    ),
    (
        "aqua:rust-cross/cargo-zigbuild",
        &["aqua:rust-cross/cargo-zigbuild"],
    ),
    (
        "github:bnjbvr/cargo-machete",
        &["github:bnjbvr/cargo-machete"],
    ),
    ("github:tailrocks/alint", &["github:tailrocks/alint"]),
    ("hk", &["packslip:github.com/jdx/hk", "aqua:jdx/hk"]),
    (
        "cargo-binstall",
        &["aqua:cargo-bins/cargo-binstall", "cargo:cargo-binstall"],
    ),
    ("github:jdx/arbitre", &["github:jdx/arbitre"]),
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

pub(super) fn backends(key: &str) -> Option<&'static [&'static str]> {
    REGISTRY
        .iter()
        .find(|(name, listed)| {
            if key.contains(':') {
                listed.contains(&key)
            } else {
                *name == key
            }
        })
        .map(|(_, listed)| *listed)
}

const CORE_SOURCES: &[(&str, &[&str], &[&str])] = &[
    (
        "bun",
        &["https://github.com/oven-sh/bun/releases/download/"],
        &["https://api.github.com/repos/oven-sh/bun/releases/assets/"],
    ),
    (
        "node",
        &[
            "https://nodejs.org/dist/",
            "https://unofficial-builds.nodejs.org/download/release/",
        ],
        &[],
    ),
    (
        "python",
        &["https://github.com/astral-sh/python-build-standalone/releases/download/"],
        &["https://api.github.com/repos/astral-sh/python-build-standalone/releases/assets/"],
    ),
    ("zig", &["https://ziglang.org/download/"], &[]),
];

pub(super) struct Sources {
    pub(super) download: Vec<String>,
    pub(super) api: Vec<String>,
}

pub(super) fn is_segment(text: &str) -> bool {
    !matches!(text, "" | "." | "..")
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

fn github_sources(repository: &str) -> Option<Sources> {
    let mut parts = repository.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (is_segment(owner) && is_segment(name)).then(|| Sources {
        download: vec![format!(
            "https://github.com/{owner}/{name}/releases/download/"
        )],
        api: vec![format!(
            "https://api.github.com/repos/{owner}/{name}/releases/assets/"
        )],
    })
}

fn core_prefixes(kind: &str, name: &str) -> (Vec<String>, Vec<String>) {
    let mut download = Vec::new();
    let mut api = Vec::new();
    for (core, downloads, apis) in CORE_SOURCES {
        if kind == "core" && *core == name {
            download.extend(downloads.iter().map(|prefix| (*prefix).to_owned()));
            api.extend(apis.iter().map(|prefix| (*prefix).to_owned()));
        }
    }
    (download, api)
}

pub(super) fn sources(backend: &str) -> Sources {
    let (kind, rest) = backend.split_once(':').unwrap_or_default();
    match kind {
        "github" | "aqua" => github_sources(rest),
        "packslip" => rest.strip_prefix("github.com/").and_then(github_sources),
        _ => None,
    }
    .unwrap_or_else(|| {
        let (download, api) = core_prefixes(kind, rest);
        Sources { download, api }
    })
}
