// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::error::one_of;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    Unhosted,
    WorkflowTaken,
    DockerfileMissing {
        image: String,
        path: String,
    },
    InputUntracked {
        image: String,
        path: String,
    },
    InputLinked {
        image: String,
        path: String,
    },
    NotLinuxRunner {
        runner: String,
    },
    UnknownRoot {
        image: String,
        root: String,
    },
    AmbiguousRoot {
        image: String,
    },
    UnknownBin {
        image: String,
        bin: String,
    },
    AmbiguousBin {
        image: String,
        bin: String,
    },
    BinNeedsFeatures {
        image: String,
        bin: String,
        feature: String,
    },
    BinFeaturesUnrecorded {
        image: String,
        bin: String,
    },
    PublishPoolShared {
        image: String,
        runner: String,
    },
    PullPoolReusable {
        image: String,
        runner: String,
    },
    ControlRunnerDiffers {
        first: String,
        second: String,
    },
    WrongPackage {
        image: String,
        bin: String,
    },
    OpensslRequired {
        image: String,
    },
    StageTracked {
        image: String,
        path: String,
    },
    ToolMissing {
        image: String,
        tool: &'static str,
    },
    ToolRepeated {
        image: String,
        tool: &'static str,
    },
    ToolKeyNotAccepted {
        image: String,
        tool: &'static str,
        keys: &'static [&'static str],
    },
    GhcrNamespace {
        image: String,
        repository: String,
    },
    RegistryShared {
        first: String,
        second: String,
        reference: String,
    },
    TagFamilies {
        first: String,
        second: String,
    },
    BranchTag {
        branch: String,
    },
    BranchReleaseVersion {
        branch: String,
    },
    CpuBaseline {
        image: String,
        path: String,
    },
    DockerfileUnread {
        image: String,
        path: String,
    },
    MutableBase {
        image: String,
        path: String,
        line: String,
        reference: String,
    },
    DockerfileSymlink {
        image: String,
        path: String,
    },
    SysrootLockMissing {
        image: String,
    },
    ProfileUndefined {
        image: String,
        profile: String,
    },
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BranchReleaseVersion { .. }
            | Self::DockerfileUnread { .. }
            | Self::MutableBase { .. }
            | Self::DockerfileSymlink { .. }
            | Self::CpuBaseline { .. }
            | Self::DockerfileMissing { .. } => self.dockerfile_or_branch(f),
            Self::BinNeedsFeatures { .. }
            | Self::BinFeaturesUnrecorded { .. }
            | Self::PublishPoolShared { .. }
            | Self::PullPoolReusable { .. }
            | Self::ControlRunnerDiffers { .. }
            | Self::Unhosted => self.feature_or_runner(f),
            Self::WorkflowTaken => f.write_str(
                ".github/workflows/image.yml is written by [[image]]; remove the declared workflow that writes it",
            ),
            Self::UnknownRoot { image, root } => write!(
                f,
                "image {image}: root `{root}` is not a Cargo root of this repository"
            ),
            Self::AmbiguousRoot { image } => write!(
                f,
                "image {image}: this repository has several Cargo roots; name one with `root`"
            ),
            Self::UnknownBin { image, bin } => write!(
                f,
                "image {image}: no package of the Cargo root has a binary target named `{bin}`"
            ),
            Self::AmbiguousBin { image, bin } => write!(
                f,
                "image {image}: several packages have a binary target named `{bin}`; name the package with `package`"
            ),
            Self::WrongPackage { image, bin } => write!(
                f,
                "image {image}: binary `{bin}` is not a target of the package named by `package`"
            ),
            Self::OpensslRequired { image } => write!(
                f,
                "image {image}: Cargo.lock holds openssl-sys, which needs OpenSSL for the target; set openssl = \"sysroot\" (the pinned Debian trixie libssl in .velnor/image-sysroot.lock), openssl = \"vendored\" (the repository enables openssl/vendored itself), or drop the native-tls dependency"
            ),
            Self::StageTracked { image, path } => write!(
                f,
                "image {image}: {path} is tracked, but the stage directory receives the compiled binaries; choose another `stage` or untrack the file"
            ),
            Self::ToolMissing { image, tool } => write!(
                f,
                "image {image}: mise.toml and mise.lock must pin `{tool}` for the zigbuild compile"
            ),
            Self::ToolKeyNotAccepted { image, tool, keys } => write!(
                f,
                "image {image}: mise.toml pins `{tool}` under a key other than the accepted ones; use {}",
                one_of(keys)
            ),
            Self::ToolRepeated { image, tool } => write!(
                f,
                "image {image}: mise.toml lists `{tool}` under more than one key"
            ),
            Self::RegistryShared {
                first,
                second,
                reference,
            } => write!(
                f,
                "images {first} and {second} both push to {reference}; two images cannot share a registry repository, because their publish jobs would overwrite each other's tags"
            ),
            Self::TagFamilies { first, second } => write!(
                f,
                "image names {first} and {second} overlap: a tag {second}-v1.2.3 also starts with {first}-v; rename one so neither name plus -v is a prefix of the other"
            ),
            Self::BranchTag { branch } => write!(
                f,
                "the default branch `{branch}` cannot be an image tag (letters, digits, `.`, `_` and `-`, at most 128 characters, no leading `.` or `-`); rename the branch or set default_branch"
            ),
            Self::InputUntracked { image, path } => write!(
                f,
                "image {image}: the input `{path}` is neither a tracked file nor a directory with tracked files, so the sparse checkout of the Dockerfile inputs would not fetch it"
            ),
            Self::InputLinked { image, path } => write!(
                f,
                "image {image}: the input `{path}` is, or sits inside, a symbolic link or a git submodule; the sparse checkout fetches only regular tracked files, so name the real directory"
            ),
            Self::NotLinuxRunner { runner } => write!(
                f,
                "the runner `{runner}` is not a Linux x64 runner; the image jobs build linux/amd64 images with Docker Buildx and install no emulation, so they need an x64 Linux runner with Docker; `control_runner` and `publish_runner` name another pool than `runner`, so the top-level `os` does not describe them and their label must name Linux x64 itself: {naming}",
                naming = velnor_model::LINUX_X64_NAMING
            ),
            Self::SysrootLockMissing { image } => write!(
                f,
                "image {image}: openssl = \"sysroot\" needs the tracked file .velnor/image-sysroot.lock"
            ),
            Self::ProfileUndefined { image, profile } => write!(
                f,
                "image {image}: the Cargo root defines no [profile.{profile}]"
            ),
            Self::GhcrNamespace { image, repository } => write!(
                f,
                "image {image}: ghcr.io repository `{repository}` must sit under the lowercase owner of this repository"
            ),
        }
    }
}

impl ImageError {
    fn dockerfile_or_branch(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BranchReleaseVersion { branch } => write!(
                f,
                "the default branch `{branch}` looks like a release version or starts with `sha-`, so its image tag would collide with a tag that a release or a commit owns; rename the branch or set default_branch"
            ),
            Self::CpuBaseline { image, path } => write!(
                f,
                "image {image}: `{path}` sets target-cpu or target-feature in rustflags, which would leak into the published linux/amd64 binary and can crash on another CPU; remove them from that file, or build the image with its own root that does not read it"
            ),
            Self::DockerfileUnread { image, path } => write!(
                f,
                "image {image}: the generator did not read `{path}`, so it cannot check that its base images are pinned; name the file Dockerfile, Dockerfile.<suffix> or <name>.Dockerfile, in UTF-8"
            ),
            Self::MutableBase {
                image,
                path,
                line,
                reference,
            } => write!(
                f,
                "image {image}: `{reference}` in `{line}` of {path} is not pinned; the publish job builds again, so a moved tag or URL would publish content that no check saw. Pin an image as name@sha256:<64 hex digits> (a stage name, a stage number and scratch are fine), an ADD of an http(s) URL with --checksum=sha256:<64 hex digits>, and an ADD of a git source with a #<40 hex digit commit> fragment"
            ),
            Self::DockerfileSymlink { image, path } => write!(
                f,
                "image {image}: `{path}` is a symbolic link or a git submodule; the publish job checks out only regular files and no submodules, so commit the file itself"
            ),
            Self::DockerfileMissing { image, path } => write!(
                f,
                "image {image}: the Dockerfile `{path}` is not a tracked file of this repository"
            ),
            _ => Ok(()),
        }
    }

    fn feature_or_runner(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BinNeedsFeatures {
                image,
                bin,
                feature,
            } => write!(
                f,
                "image {image}: binary `{bin}` requires the feature `{feature}`, which the image does not enable; name it (or a feature that enables it) in `features`, or keep default_features on when a default feature enables it"
            ),
            Self::BinFeaturesUnrecorded { image, bin } => write!(
                f,
                "image {image}: binary `{bin}` has required-features that .velnor/rust-metadata.json does not name; run velnor-gen generate with a helper pin that records required-features"
            ),
            Self::PublishPoolShared { image, runner } => write!(
                f,
                "image {image}: `{runner}` is a self-hosted runner shared with the pull request build, so code of a pull request could persist on it and reach the registry credentials of the publish job; set publish_runner to a separate pool that no pull request reaches (the same label as the runner is accepted, but the publish job then runs on a pool that pull request builds reach and exposes the registry credentials to it)"
            ),
            Self::PullPoolReusable { image, runner } => write!(
                f,
                "image {image}: `{runner}` is a self-hosted runner and would run a job that holds the Docker Hub pull login, which stays in the runner user's Docker configuration; set image.docker_hub_pull.runner = {{ labels = [\"{runner}\"], ephemeral = true }} only when every runner of that label takes one job on a fresh runner and is destroyed after it (generation cannot verify that), or remove the table"
            ),
            Self::Unhosted => f.write_str(
                "[[image]] needs a repository on GitHub: the generated workflow names the repository it may publish from, and this checkout has no origin remote that names one",
            ),
            Self::ControlRunnerDiffers { first, second } => write!(
                f,
                "images {first} and {second} set different control_runner values, but one gate job serves all images; set the same control_runner on both"
            ),
            _ => Ok(()),
        }
    }
}
