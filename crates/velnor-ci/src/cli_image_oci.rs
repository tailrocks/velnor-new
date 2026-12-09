// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::Args;

use crate::image_publish::pins::{ArchiveSha256, Revision};
use crate::image_publish::target::{Tag, Target};

#[derive(Debug, Args)]
pub struct ImageSealArgs {
    #[arg(long, help = "The OCI archive the build job wrote")]
    pub archive: PathBuf,
    #[arg(
        long,
        value_parser = Revision::parse,
        help = "The source commit, as 40 lowercase hex characters; the runtime image must carry it as its org.opencontainers.image.revision label"
    )]
    pub revision: Revision,
    #[arg(
        long,
        help = "Require BuildKit provenance and SBOM attestations; without it, refuse an archive that has attestations"
    )]
    pub attestations: bool,
}

#[derive(Debug, Args)]
pub struct ImagePushOciArgs {
    #[arg(long, help = "The OCI archive the build job sealed")]
    pub archive: PathBuf,
    #[arg(
        long,
        value_parser = ArchiveSha256::parse,
        help = "The archive-sha256 output of image seal, as 64 lowercase hex characters"
    )]
    pub archive_sha256: ArchiveSha256,
    #[arg(
        long,
        value_parser = Revision::parse,
        help = "The source commit, as 40 lowercase hex characters"
    )]
    pub revision: Revision,
    #[arg(
        long,
        value_parser = Tag::parse,
        help = "The only tag to write, after every blob and manifest is in the registry; it must be sha-<revision>"
    )]
    pub tag: Tag,
    #[arg(
        long,
        required = true,
        value_parser = Target::parse,
        help = "A registry repository as ghcr.io/<namespace>/<name>, docker.io/<namespace>/<name> or index.docker.io/<namespace>/<name>; repeat for each registry"
    )]
    pub image: Vec<Target>,
    #[arg(
        long,
        help = "Require BuildKit provenance and SBOM attestations; without it, refuse an archive that has attestations"
    )]
    pub attestations: bool,
}
