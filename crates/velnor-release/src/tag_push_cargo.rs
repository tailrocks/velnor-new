// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseCargo {
    Build,
    Zigbuild,
    Metadata,
}

impl ReleaseCargo {
    pub const ALL: [Self; 3] = [Self::Build, Self::Zigbuild, Self::Metadata];

    #[must_use]
    pub const fn subcommand(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Zigbuild => "zigbuild",
            Self::Metadata => "metadata",
        }
    }
}

const ENV_CONTROL_NAMES: &[&str] = &["PATH", "CC", "CXX", "AR", "LD", "RANLIB"];

const ENV_CONTROL_PREFIXES: &[&str] = &[
    "LD_",
    "DYLD_",
    "RUSTC",
    "RUSTDOC",
    "RUSTFLAGS",
    "RUSTUP_",
    "CARGO_",
    "GIT_",
    "CC_",
    "CXX_",
    "AR_",
];

const OPTION_FLAGS: &[&str] = &["--config", "-Z", "--target-dir"];

pub(crate) fn env_control(document: &Value) -> Option<String> {
    document
        .get("env")?
        .as_table()?
        .keys()
        .find(|name| {
            let upper = name.to_ascii_uppercase();
            ENV_CONTROL_NAMES.contains(&upper.as_str())
                || ENV_CONTROL_PREFIXES
                    .iter()
                    .any(|prefix| upper.starts_with(prefix))
        })
        .cloned()
}

fn words(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => text.split_whitespace().collect(),
        Value::Array(items) => items.iter().flat_map(words).collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn refused_alias(document: &Value) -> Option<String> {
    document
        .get("alias")?
        .as_table()?
        .iter()
        .find(|(name, value)| {
            ReleaseCargo::ALL
                .iter()
                .any(|cargo| cargo.subcommand() == name.as_str())
                || words(value).iter().any(|word| {
                    OPTION_FLAGS.iter().any(|flag| {
                        word.strip_prefix(flag).is_some_and(|rest| {
                            *flag == "-Z" || rest.is_empty() || rest.starts_with('=')
                        })
                    })
                })
        })
        .map(|(name, _)| name.clone())
}
