// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read;
use std::path::Path;

use super::CopyRun;
use crate::cli_image_oci::{ImagePushOciArgs, ImageSealArgs};
use crate::error::CiError;
use crate::image_candidate::archive::Scanned;
use crate::image_candidate::hashing::sha256_hex;
use crate::image_candidate::oci::{self, Attestations, BlobSource, Object, Planned};
use crate::image_publish::digest::Digest;
use crate::image_publish::location::Kind;
use crate::image_publish::target::{Host, Tag, Target};
use crate::io::append_file;
use crate::io::image_candidate::publish::{Credential, Registry, parallel};
use crate::io::image_candidate::{FileSource, fail, regular, scan_archive};

fn output_file(output: Option<&Path>) -> Result<&Path, CiError> {
    output.map_or_else(|| fail("GITHUB_OUTPUT is not set."), Ok)
}

fn open(path: &Path) -> Result<(Scanned, FileSource), CiError> {
    let scan = scan_archive(path)?;
    Ok((
        scan,
        FileSource {
            path: path.to_path_buf(),
        },
    ))
}

pub(super) fn seal(args: &ImageSealArgs, output: Option<&Path>) -> Result<String, CiError> {
    regular(&args.archive, "OCI archive")?;
    let output = output_file(output)?;
    let (scan, source) = open(&args.archive)?;
    let planned = oci::plan(
        &scan,
        &source,
        args.revision.as_str(),
        Attestations::from(args.attestations),
    )?;
    let root = planned.root.digest.as_str();
    append_file(
        output,
        &format!("archive-sha256={}\ndigest={root}\n", scan.archive_sha),
    )?;
    Ok(format!(
        "Sealed OCI archive sha256:{} with image digest {root}.\n",
        scan.archive_sha
    ))
}

fn credential<'a>(run: &'a CopyRun<'_>, target: &Target) -> Result<&'a Credential, CiError> {
    let found = match target.host {
        Host::Ghcr => run.ghcr.as_ref(),
        Host::DockerHub => run.hub.as_ref(),
    };
    found.map_or_else(
        || {
            fail(format!(
                "Credentials for {} are missing.",
                target.host.name()
            ))
        },
        Ok,
    )
}

fn manifest_bytes(
    source: &FileSource,
    scan: &Scanned,
    object: &Object,
) -> Result<Vec<u8>, CiError> {
    let unreadable = || CiError::new("Cannot read OCI manifest bytes.");
    let blob = scan.blobs.get(object.digest.hex()).ok_or_else(unreadable)?;
    let mut data = Vec::new();
    source
        .open(blob)
        .and_then(|mut stream| stream.read_to_end(&mut data))
        .map_err(|_| unreadable())?;
    if data.len() as u64 != object.size || sha256_hex(&data) != object.digest.hex() {
        return fail("OCI manifest bytes changed after validation.");
    }
    Ok(data)
}

struct Copy<'a> {
    run: &'a CopyRun<'a>,
    scan: &'a Scanned,
    source: &'a FileSource,
    planned: &'a Planned,
    tag: &'a Tag,
}

impl Copy<'_> {
    fn to(&self, target: &Target, credential: &Credential) -> Result<String, CiError> {
        let registry = Registry::login(self.run.transport, target, credential)?;
        parallel::each(&self.planned.blobs, &|blob| {
            let entry = &self.scan.blobs[blob.digest.hex()];
            registry.push_blob(&blob.digest, blob.size, &|| self.source.open(entry))?;
            registry.verify(Kind::Blobs, &blob.digest, blob.size)
        })?;
        for child in &self.planned.children {
            let bytes = manifest_bytes(self.source, self.scan, child)?;
            registry.push_manifest(&child.digest, child.media, &bytes)?;
        }
        let root = &self.planned.root;
        let bytes = manifest_bytes(self.source, self.scan, root)?;
        registry.push_manifest(&root.digest, root.media, &bytes)?;
        let previous = registry.tag_digest(self.tag)?;
        let tag = self.tag.as_str();
        let digest = root.digest.as_str();
        match previous {
            Some(known) if known == root.digest => {
                registry.verify_tag(self.tag, &root.digest, root.media, root.size)?;
                Ok(format!("{target}:{tag} already names {digest}.\n"))
            }
            other => {
                registry.put_tag(self.tag, &root.digest, root.media, &bytes)?;
                Ok(moved(target, tag, digest, other.as_ref()))
            }
        }
    }
}

fn moved(target: &Target, tag: &str, digest: &str, previous: Option<&Digest>) -> String {
    match previous {
        Some(old) => format!("{target}:{tag} moved from {} to {digest}.\n", old.as_str()),
        None => format!("{target}:{tag} now names {digest}.\n"),
    }
}

pub(super) fn push(args: &ImagePushOciArgs, run: &CopyRun<'_>) -> Result<String, CiError> {
    if args.tag.as_str() != format!("sha-{}", args.revision.as_str()) {
        return fail("The tag must be sha-<revision>.");
    }
    regular(&args.archive, "OCI archive")?;
    let output = output_file(run.output.as_deref())?;
    let credentials = args
        .image
        .iter()
        .map(|target| credential(run, target))
        .collect::<Result<Vec<_>, _>>()?;
    let (scan, source) = open(&args.archive)?;
    if scan.archive_sha != args.archive_sha256.as_str() {
        return fail("OCI archive is not the sealed archive.");
    }
    let planned = oci::plan(
        &scan,
        &source,
        args.revision.as_str(),
        Attestations::from(args.attestations),
    )?;
    let copy = Copy {
        run,
        scan: &scan,
        source: &source,
        planned: &planned,
        tag: &args.tag,
    };
    let mut report = String::new();
    for (target, credential) in args.image.iter().zip(credentials) {
        report.push_str(&copy.to(target, credential)?);
    }
    append_file(
        output,
        &format!("digest={}\n", planned.root.digest.as_str()),
    )?;
    Ok(report)
}
