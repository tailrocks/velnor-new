// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_ci::image_candidate::hashing::sha256_hex;

use crate::image_candidate::fixture::{gzip, header_mode, tar, tar_members};

pub(crate) const REAL: &[u8] = include_bytes!("../../data/oci_copy/buildkit-0.35.1-attested.tar");
pub(crate) const REAL_PLAIN: &[u8] =
    include_bytes!("../../data/oci_copy/buildkit-0.35.1-plain.tar");
pub(crate) const MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
pub(crate) const INDEX: &str = "application/vnd.oci.image.index.v1+json";

pub(crate) fn digest(data: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(data))
}

fn json_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_else(|e| unreachable!("{e}"))
}

fn octal(field: &[u8]) -> usize {
    let text: String = field
        .iter()
        .take_while(|byte| **byte != 0 && **byte != b' ')
        .map(|byte| char::from(*byte))
        .collect();
    usize::from_str_radix(&text, 8).unwrap_or_default()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Archive {
    pub(crate) entries: Vec<(String, Vec<u8>)>,
}

impl Archive {
    pub(crate) fn unpack(bytes: &[u8]) -> Self {
        let mut entries = Vec::new();
        let mut at = 0;
        while at + 512 <= bytes.len() && bytes[at..at + 512].iter().any(|byte| *byte != 0) {
            let block = &bytes[at..at + 512];
            let name_end = block[..100]
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(100);
            let name = String::from_utf8_lossy(&block[..name_end]).into_owned();
            let size = octal(&block[124..136]);
            at += 512;
            entries.push((name, bytes[at..at + size].to_vec()));
            at += size.div_ceil(512) * 512;
        }
        Self { entries }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        tar_members(
            self.entries
                .iter()
                .map(|(name, data)| {
                    let kind = if name.ends_with('/') { b'5' } else { b'0' };
                    let mut out = header_mode(name, data.len(), kind, 0o644);
                    out.extend_from_slice(data);
                    out.resize(out.len().div_ceil(512) * 512, 0);
                    out
                })
                .collect(),
        )
    }

    pub(crate) fn get(&self, name: &str) -> Vec<u8> {
        self.entries
            .iter()
            .find(|(known, _)| known == name)
            .map_or_else(Vec::new, |(_, data)| data.clone())
    }

    pub(crate) fn set(&mut self, name: &str, data: &[u8]) {
        match self.entries.iter_mut().find(|(known, _)| known == name) {
            Some((_, slot)) => *slot = data.to_vec(),
            None => self.entries.push((name.to_owned(), data.to_vec())),
        }
    }

    pub(crate) fn remove(&mut self, name: &str) {
        self.entries.retain(|(known, _)| known != name);
    }

    pub(crate) fn blob_name(digest: &str) -> String {
        format!("blobs/sha256/{}", digest.trim_start_matches("sha256:"))
    }

    pub(crate) fn blob(&self, digest: &str) -> Vec<u8> {
        self.get(&Self::blob_name(digest))
    }

    pub(crate) fn add_blob(&mut self, data: &[u8]) -> String {
        let id = digest(data);
        self.set(&Self::blob_name(&id), data);
        id
    }

    pub(crate) fn blobs(&self) -> Vec<(String, Vec<u8>)> {
        self.entries
            .iter()
            .filter_map(|(name, data)| {
                let hex = name.strip_prefix("blobs/sha256/")?;
                (!hex.is_empty()).then(|| (format!("sha256:{hex}"), data.clone()))
            })
            .collect()
    }

    pub(crate) fn root_digest(&self) -> String {
        let index: Value =
            serde_json::from_slice(&self.get("index.json")).unwrap_or_else(|e| unreachable!("{e}"));
        index["manifests"][0]["digest"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn manifests(&self) -> Vec<(String, Vec<u8>, String)> {
        self.blobs()
            .into_iter()
            .filter_map(|(id, data)| {
                let media = serde_json::from_slice::<Value>(&data)
                    .ok()?
                    .get("mediaType")?
                    .as_str()?
                    .to_owned();
                [MANIFEST, INDEX]
                    .contains(&media.as_str())
                    .then_some((id, data, media))
            })
            .collect()
    }

    pub(crate) fn plain_blobs(&self) -> Vec<(String, Vec<u8>)> {
        let manifests: Vec<String> = self.manifests().into_iter().map(|(id, ..)| id).collect();
        self.blobs()
            .into_iter()
            .filter(|(id, _)| !manifests.contains(id))
            .collect()
    }
}

pub(crate) struct Built {
    pub(crate) archive: Archive,
    pub(crate) attestation: String,
    pub(crate) layers: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) enum SubjectSize {
    Honest,
    Missing,
    Whole,
    Is(Value),
}

#[derive(Clone, Debug)]
pub(crate) struct Model {
    pub(crate) layers: Vec<Vec<u8>>,
    pub(crate) config: Value,
    pub(crate) runtime: Value,
    pub(crate) att_layers: Vec<(Value, Vec<u8>)>,
    pub(crate) attestation: Value,
    pub(crate) root: Value,
    pub(crate) index: Value,
    pub(crate) subject: Option<String>,
    pub(crate) reference: Option<String>,
    pub(crate) plain: bool,
    pub(crate) layer_size: Option<u64>,
    pub(crate) subject_size: SubjectSize,
    pub(crate) sbom_only: bool,
    pub(crate) repeat_size: Option<u64>,
}

fn parse(data: &[u8]) -> Value {
    serde_json::from_slice(data).unwrap_or_else(|e| unreachable!("{e}"))
}

const SPDX: &str = "https://spdx.dev/Document";

fn descriptors_of(manifest: &Value) -> Vec<Value> {
    manifest["layers"].as_array().cloned().unwrap_or_default()
}

fn wire(descriptor: &mut Value, data: &[u8]) {
    descriptor["digest"] = json!(digest(data));
    descriptor["size"] = json!(data.len());
}

impl Model {
    pub(crate) fn real() -> Self {
        Self::from(&Archive::unpack(REAL))
    }

    pub(crate) fn plain() -> Self {
        Self::from(&Archive::unpack(REAL_PLAIN))
    }

    fn from(archive: &Archive) -> Self {
        let index = parse(&archive.get("index.json"));
        let entry = index["manifests"][0].clone();
        let top = parse(&archive.blob(entry["digest"].as_str().unwrap_or_default()));
        let plain = entry["mediaType"] == MANIFEST;
        let (runtime_id, root) = if plain {
            (
                entry["digest"].as_str().unwrap_or_default().to_owned(),
                Value::Null,
            )
        } else {
            (
                top["manifests"][0]["digest"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                top.clone(),
            )
        };
        let runtime = parse(&archive.blob(&runtime_id));
        let config = parse(&archive.blob(runtime["config"]["digest"].as_str().unwrap_or_default()));
        let layers = runtime["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|layer| archive.blob(layer["digest"].as_str().unwrap_or_default()))
            .collect();
        let (attestation, att_layers) = if plain {
            (Value::Null, Vec::new())
        } else {
            let id = root["manifests"][1]["digest"].as_str().unwrap_or_default();
            let attestation = parse(&archive.blob(id));
            let layers = attestation["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|layer| {
                    let data = archive.blob(layer["digest"].as_str().unwrap_or_default());
                    (layer.clone(), data)
                })
                .collect();
            (attestation, layers)
        };
        Self {
            layers,
            config,
            runtime,
            att_layers,
            attestation,
            root,
            index,
            subject: None,
            reference: None,
            plain,
            layer_size: None,
            subject_size: SubjectSize::Honest,
            sbom_only: false,
            repeat_size: None,
        }
    }

    pub(crate) fn with_layers(mut self, count: usize) -> Self {
        let template = self.runtime["layers"][0].clone();
        let tars: Vec<Vec<u8>> = (0..count)
            .map(|n| {
                let body = format!("layer-{n}").into_bytes();
                tar(&[(format!("file-{n}").as_str(), body.as_slice())])
            })
            .collect();
        self.config["rootfs"]["diff_ids"] =
            Value::Array(tars.iter().map(|data| json!(digest(data))).collect());
        self.layers = tars.iter().map(|data| gzip(data)).collect();
        self.runtime["layers"] = Value::Array(vec![template; count]);
        self
    }

    fn size_subject(&self, attestation: &mut Value, runtime_len: usize) {
        match &self.subject_size {
            SubjectSize::Honest => attestation["subject"]["size"] = json!(runtime_len),
            SubjectSize::Missing => {
                attestation["subject"]
                    .as_object_mut()
                    .map(|map| map.remove("size"));
            }
            SubjectSize::Whole => {
                let size = u32::try_from(runtime_len).unwrap_or(u32::MAX);
                attestation["subject"]["size"] = json!(f64::from(size));
            }
            SubjectSize::Is(value) => attestation["subject"]["size"] = value.clone(),
        }
    }

    pub(crate) fn build(&self) -> Built {
        let mut archive = Archive {
            entries: vec![
                ("blobs/".to_owned(), vec![]),
                ("blobs/sha256/".to_owned(), vec![]),
            ],
        };
        let mut runtime = self.runtime.clone();
        let layers: Vec<String> = self
            .layers
            .iter()
            .map(|data| archive.add_blob(data))
            .collect();
        for (slot, data) in runtime["layers"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .zip(&self.layers)
        {
            wire(slot, data);
        }
        if let Some(size) = self.layer_size {
            runtime["layers"][0]["size"] = json!(size);
        }
        let config = json_bytes(&self.config);
        archive.add_blob(&config);
        wire(&mut runtime["config"], &config);
        let runtime_bytes = json_bytes(&runtime);
        let runtime_id = archive.add_blob(&runtime_bytes);
        let mut index = self.index.clone();
        if self.plain {
            wire(&mut index["manifests"][0], &runtime_bytes);
            return Self::finish(archive, &index, String::new(), layers);
        }
        let mut attestation = self.attestation.clone();
        let mut descriptors = Vec::new();
        for (descriptor, data) in &self.att_layers {
            let mut descriptor = descriptor.clone();
            wire(&mut descriptor, data);
            archive.add_blob(data);
            descriptors.push(descriptor);
        }
        attestation["layers"] = Value::Array(descriptors);
        let empty = b"{}";
        archive.add_blob(empty);
        wire(&mut attestation["config"], empty);
        attestation["subject"]["digest"] =
            json!(self.subject.clone().unwrap_or_else(|| runtime_id.clone()));
        self.size_subject(&mut attestation, runtime_bytes.len());
        let attestation_bytes = json_bytes(&attestation);
        let attestation_id = archive.add_blob(&attestation_bytes);
        let sbom_only_bytes = self.sbom_only.then(|| {
            let mut only = attestation.clone();
            let sbom: Vec<Value> = descriptors_of(&attestation)
                .into_iter()
                .filter(|layer| layer["annotations"]["in-toto.io/predicate-type"] == SPDX)
                .collect();
            only["layers"] = Value::Array(sbom);
            let bytes = json_bytes(&only);
            archive.add_blob(&bytes);
            bytes
        });
        let mut root = self.root.clone();
        wire(&mut root["manifests"][0], &runtime_bytes);
        for child in root["manifests"]
            .as_array_mut()
            .into_iter()
            .flatten()
            .skip(1)
        {
            wire(child, &attestation_bytes);
            child["annotations"]["vnd.docker.reference.digest"] =
                json!(self.reference.clone().unwrap_or_else(|| runtime_id.clone()));
        }
        if let Some(bytes) = &sbom_only_bytes {
            let mut extra = root["manifests"][1].clone();
            wire(&mut extra, bytes);
            if let Some(children) = root["manifests"].as_array_mut() {
                children.push(extra);
            }
        }
        if let Some(size) = self.repeat_size {
            let mut again = root["manifests"][1].clone();
            again["size"] = json!(size);
            if let Some(children) = root["manifests"].as_array_mut() {
                children.push(again);
            }
        }
        let root_bytes = json_bytes(&root);
        archive.add_blob(&root_bytes);
        wire(&mut index["manifests"][0], &root_bytes);
        Self::finish(archive, &index, attestation_id, layers)
    }

    fn finish(
        mut archive: Archive,
        index: &Value,
        attestation: String,
        layers: Vec<String>,
    ) -> Built {
        archive.set("index.json", &json_bytes(index));
        archive.set("oci-layout", br#"{"imageLayoutVersion":"1.0.0"}"#);
        Built {
            archive,
            attestation,
            layers,
        }
    }

    pub(crate) fn rebuilt(&self) -> Archive {
        self.build().archive
    }
}
