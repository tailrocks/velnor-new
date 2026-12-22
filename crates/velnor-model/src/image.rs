// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::RunnerLabel;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageOpenssl {
    None,
    Sysroot,
    Vendored,
}

impl ImageOpenssl {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Sysroot => "sysroot",
            Self::Vendored => "vendored",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImagePrBuild {
    Inputs,
    Always,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageHost {
    DockerHub,
    Ghcr,
}

impl ImageHost {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::DockerHub => "docker.io",
            Self::Ghcr => "ghcr.io",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageVisibility {
    Private,
    Public,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageCredential {
    pub context: String,
    pub name: String,
}

impl ImageCredential {
    #[must_use]
    pub fn expression(&self) -> String {
        format!("${{{{ {}.{} }}}}", self.context, self.name)
    }

    #[must_use]
    pub fn from_expression(expression: &str) -> Option<Self> {
        let (context, name) = expression
            .strip_prefix("${{ ")?
            .strip_suffix(" }}")?
            .split_once('.')?;
        (matches!(context, "secrets" | "vars")
            && !name.is_empty()
            && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then(|| Self {
            context: context.to_owned(),
            name: name.to_owned(),
        })
    }

    #[must_use]
    pub fn may_be_pull_token(&self) -> bool {
        self.context == "secrets" && Self::names_pull_token(&self.name)
    }

    #[must_use]
    pub fn may_be_pull_username(&self) -> bool {
        self.context == "vars" || Self::names_pull_username(&self.name)
    }

    #[must_use]
    pub fn names_pull_token(secret: &str) -> bool {
        secret.to_ascii_uppercase().ends_with("PULL_TOKEN")
    }

    #[must_use]
    pub fn names_pull_username(secret: &str) -> bool {
        secret.to_ascii_uppercase().ends_with("USERNAME")
    }

    #[must_use]
    pub fn reserved_for_pull_login(secret: &str) -> bool {
        Self::names_pull_token(secret) || Self::names_pull_username(secret)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRegistry {
    pub host: ImageHost,
    pub repository: String,
    pub username: Option<ImageCredential>,
    pub token: Option<ImageCredential>,
    pub visibility: ImageVisibility,
}

impl ImageRegistry {
    #[must_use]
    pub fn reference(&self) -> String {
        format!("{}/{}", self.host.name(), self.repository)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageConfig {
    pub name: String,
    pub bins: Vec<String>,
    pub package: Option<String>,
    pub root: Option<String>,
    pub features: Vec<String>,
    pub default_features: bool,
    pub profile: String,
    pub dockerfile: String,
    pub context: String,
    pub stage: String,
    pub inputs: Vec<String>,
    pub glibc: String,
    pub openssl: ImageOpenssl,
    pub pr_build: ImagePrBuild,
    pub attestations: bool,
    pub pr_only_checks: Vec<String>,
    pub release_actors: Vec<String>,
    pub timeout_minutes: u16,
    pub control_runner: Option<RunnerLabel>,
    pub publish_runner: Option<RunnerLabel>,
    pub registries: Vec<ImageRegistry>,
    pub hub_pull: Option<(ImageCredential, ImageCredential)>,
    pub hub_pull_runners: Vec<RunnerLabel>,
    pub pinned: Option<PinnedImage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedImage {
    pub source_sha: String,
    pub checkout_sha: String,
    pub tree_sha: String,
    pub pull_request: u64,
    pub image_run: u64,
    pub ci_run: u64,
    pub artifact_id: u64,
    pub artifact_sha256: String,
    pub binary_sha256: String,
}

impl ImageConfig {
    #[must_use]
    pub fn profile_directory(&self) -> &str {
        if self.profile == "dev" {
            "debug"
        } else {
            &self.profile
        }
    }

    #[must_use]
    pub fn tag_glob(&self) -> String {
        format!("{}-v[0-9]*.[0-9]*.[0-9]*", self.name)
    }
}
