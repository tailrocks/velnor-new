// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use super::archive::{Archive, MANIFEST, REAL, REAL_PLAIN, digest, json_bytes};
use crate::image_candidate::fixture::{gzip, tar};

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
    pub(crate) runtime_as_attestation: bool,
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
            runtime_as_attestation: false,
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

    fn append_children(&self, root: &mut Value, runtime_bytes: &[u8]) {
        let mut added = Vec::new();
        if let Some(size) = self.repeat_size {
            let mut again = root["manifests"][1].clone();
            again["size"] = json!(size);
            added.push(again);
        }
        if self.runtime_as_attestation {
            let mut pointing = root["manifests"][1].clone();
            wire(&mut pointing, runtime_bytes);
            added.push(pointing);
        }
        if let Some(children) = root["manifests"].as_array_mut() {
            children.extend(added);
        }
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
        self.append_children(&mut root, &runtime_bytes);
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
