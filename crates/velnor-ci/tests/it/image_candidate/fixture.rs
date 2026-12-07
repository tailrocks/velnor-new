// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Cursor, Read, Write};

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};
use velnor_ci::image_candidate::archive::{Blob, scan};
use velnor_ci::image_candidate::hashing::sha256_hex;
use velnor_ci::image_candidate::oci::{BlobSource, verify};

pub(crate) const LAYER: &str = "application/vnd.oci.image.layer.v1.tar";
pub(crate) const LAYER_GZ: &str = "application/vnd.oci.image.layer.v1.tar+gzip";

pub(crate) fn digest(data: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(data))
}

pub(crate) fn header(name: &str, size: usize, kind: u8) -> Vec<u8> {
    header_mode(name, size, kind, 0o644)
}

fn seal(mut block: Vec<u8>) -> Vec<u8> {
    block[148..156].copy_from_slice(b"        ");
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    block
}

pub(crate) fn header_gnu(name: &str, size: usize, kind: u8, mode: u32, times: &[u8]) -> Vec<u8> {
    let mut block = header_mode(name, size, kind, mode);
    block[257..265].copy_from_slice(b"ustar  \0");
    block[345..345 + times.len()].copy_from_slice(times);
    seal(block)
}

pub(crate) fn header_v7(name: &str, size: usize, kind: u8, mode: u32, tail: &[u8]) -> Vec<u8> {
    let mut block = header_mode(name, size, kind, mode);
    block[257..265].fill(0);
    block[345..345 + tail.len()].copy_from_slice(tail);
    seal(block)
}

pub(crate) fn header_posix(name: &str, size: usize, kind: u8, mode: u32, prefix: &str) -> Vec<u8> {
    let mut block = header_mode(name, size, kind, mode);
    block[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    seal(block)
}

pub(crate) fn with_data(mut header: Vec<u8>, data: &[u8]) -> Vec<u8> {
    header.extend_from_slice(data);
    header.resize(header.len().div_ceil(512) * 512, 0);
    header
}

pub(crate) fn header_mode(name: &str, size: usize, kind: u8, mode: u32) -> Vec<u8> {
    let mut block = vec![0u8; 512];
    block[..name.len()].copy_from_slice(name.as_bytes());
    block[100..107].copy_from_slice(format!("{mode:07o}").as_bytes());
    block[108..115].copy_from_slice(b"0000000");
    block[116..123].copy_from_slice(b"0000000");
    block[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    block[136..148].copy_from_slice(b"00000000000\0");
    block[148..156].copy_from_slice(b"        ");
    block[156] = kind;
    block[257..263].copy_from_slice(b"ustar\0");
    block[263..265].copy_from_slice(b"00");
    let sum: u32 = block.iter().map(|byte| u32::from(*byte)).sum();
    block[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    block
}

pub(crate) fn member(name: &str, data: &[u8], kind: u8) -> Vec<u8> {
    member_mode(name, data, kind, 0o644)
}

pub(crate) fn member_mode(name: &str, data: &[u8], kind: u8, mode: u32) -> Vec<u8> {
    let mut out = header_mode(name, data.len(), kind, mode);
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(512) * 512, 0);
    out
}

pub(crate) fn tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    tar_members(
        entries
            .iter()
            .map(|(name, data)| member(name, data, b'0'))
            .collect(),
    )
}

pub(crate) fn tar_members(members: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out: Vec<u8> = members.into_iter().flatten().collect();
    out.extend_from_slice(&[0u8; 1024]);
    out
}

pub(crate) fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .unwrap_or_else(|e| unreachable!("{e}"));
    encoder.finish().unwrap_or_else(|e| unreachable!("{e}"))
}

pub(crate) struct Image {
    pub(crate) entries: Vec<(String, Vec<u8>)>,
}

pub(crate) const REVISION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

pub(crate) struct Spec<'a> {
    pub(crate) layers: Vec<(Vec<u8>, &'a str)>,
    pub(crate) revision: Option<String>,
    pub(crate) diff_ids: Option<Vec<String>>,
    pub(crate) platform: Value,
}

pub(crate) fn spec(layers: Vec<(Vec<u8>, &str)>) -> Spec<'_> {
    Spec {
        layers,
        revision: Some(REVISION.to_owned()),
        diff_ids: None,
        platform: json!({"architecture": "amd64", "os": "linux"}),
    }
}

pub(crate) fn plain_layer() -> Vec<u8> {
    tar(&[("job-image", b"job-image-ok")])
}

pub(crate) fn build(spec: &Spec<'_>) -> Image {
    let diffs: Vec<String> = spec.diff_ids.clone().unwrap_or_else(|| {
        spec.layers
            .iter()
            .map(|(data, media)| {
                if media.ends_with("+gzip") {
                    digest(&gunzip(data))
                } else {
                    digest(data)
                }
            })
            .collect()
    });
    let mut config = json!({"architecture": "amd64", "os": "linux",
        "rootfs": {"type": "layers", "diff_ids": diffs}});
    if let Some(revision) = &spec.revision {
        config["config"] = json!({"Labels": {"org.opencontainers.image.revision": revision}});
    }
    let config = config.to_string().into_bytes();
    let layers: Vec<Value> = spec
        .layers
        .iter()
        .map(
            |(data, media)| json!({"mediaType": media, "digest": digest(data), "size": data.len()}),
        )
        .collect();
    let manifest = json!({"schemaVersion": 2,
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "config": {"mediaType": "application/vnd.oci.image.config.v1+json",
            "digest": digest(&config), "size": config.len()},
        "layers": layers})
    .to_string()
    .into_bytes();
    let index = json!({"schemaVersion": 2, "manifests": [{
        "mediaType": "application/vnd.oci.image.manifest.v1+json",
        "digest": digest(&manifest), "size": manifest.len(), "platform": spec.platform}]})
    .to_string()
    .into_bytes();
    let mut entries = vec![
        (
            "oci-layout".to_owned(),
            br#"{"imageLayoutVersion":"1.0.0"}"#.to_vec(),
        ),
        ("index.json".to_owned(), index),
    ];
    let mut blobs = vec![manifest, config];
    blobs.extend(spec.layers.iter().map(|(data, _)| data.clone()));
    for data in blobs {
        let name = format!("blobs/sha256/{}", sha256_hex(&data));
        if entries.iter().all(|(known, _)| *known != name) {
            entries.push((name, data));
        }
    }
    Image { entries }
}

pub(crate) fn gunzip(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(data)
        .read_to_end(&mut out)
        .unwrap_or_else(|e| unreachable!("{e}"));
    out
}

impl Image {
    pub(crate) fn archive(&self) -> Vec<u8> {
        let entries: Vec<(&str, &[u8])> = self
            .entries
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice()))
            .collect();
        tar(&entries)
    }

    pub(crate) fn replace(&mut self, name_of: impl Fn(&[u8]) -> bool, with: &[u8]) {
        for (_, data) in &mut self.entries {
            if name_of(data) {
                *data = with.to_vec();
            }
        }
    }
}

struct Memory(Vec<u8>);

impl BlobSource for Memory {
    fn open(&self, blob: &Blob) -> std::io::Result<Box<dyn Read + Send + '_>> {
        let start = usize::try_from(blob.offset).unwrap_or(usize::MAX);
        let end = start.saturating_add(usize::try_from(blob.size).unwrap_or(usize::MAX));
        let slice = self.0.get(start..end).unwrap_or_default();
        Ok(Box::new(Cursor::new(slice.to_vec())))
    }
}

pub(crate) fn check(archive: &[u8]) -> Result<Value, String> {
    check_for(archive, REVISION)
}

pub(crate) fn check_for(archive: &[u8], revision: &str) -> Result<Value, String> {
    let scanned = scan(Cursor::new(archive.to_vec())).map_err(|e| e.to_string())?;
    verify(&scanned, &Memory(archive.to_vec()), revision).map_err(|e| e.to_string())
}

pub(crate) fn refused(archive: &[u8]) -> String {
    check(archive)
        .err()
        .unwrap_or_else(|| "ACCEPTED".to_owned())
}
