// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use serde_json::{Value, json};
use velnor_ci::image_candidate::archive::scan;
use velnor_ci::image_candidate::hashing::Hashing;

use super::harness::{Job, Rig};
use super::model::Model;
use crate::image_candidate::fixture::header_mode;

const GIB: u64 = 1 << 30;

struct Row {
    label: &'static str,
    control: Model,
    over: Model,
    message: &'static str,
}

fn padded(size: usize) -> impl Fn(&mut Model) {
    move |model| model.runtime["annotations"] = json!({"pad": "x".repeat(size)})
}

fn extra_children(count: usize) -> impl Fn(&mut Model) {
    move |model| {
        let attestation = model.root["manifests"][1].clone();
        let mut children = model.root["manifests"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        children.extend(std::iter::repeat_n(attestation, count));
        model.root["manifests"] = Value::Array(children);
    }
}

fn index_padding(size: usize) -> impl Fn(&mut Model) {
    move |model| model.index["manifests"][0]["annotations"]["pad"] = json!("x".repeat(size))
}

fn pair(edit_control: impl Fn(&mut Model), edit_over: impl Fn(&mut Model)) -> (Model, Model) {
    let (mut control, mut over) = (Model::real(), Model::real());
    edit_control(&mut control);
    edit_over(&mut over);
    (control, over)
}

fn rows() -> Vec<Row> {
    let blobs = Row {
        label: "65 blobs",
        control: Model::real().with_layers(57),
        over: Model::real().with_layers(58),
        message: "OCI archive has too many blobs.",
    };
    let (control, over) = pair(padded((2 << 20) - 4096), padded(2 << 20));
    let manifest = Row {
        label: "a manifest over 2 MiB",
        control,
        over,
        message: "OCI manifest exceeds its size limit.",
    };
    let (control, over) = pair(index_padding((1 << 20) - 4096), index_padding(1 << 20));
    let metadata = Row {
        label: "metadata over 1 MiB",
        control,
        over,
        message: "OCI metadata file is too large: index.json",
    };
    let (control, over) = pair(extra_children(6), extra_children(7));
    let children = Row {
        label: "a root index of nine children",
        control,
        over,
        message: "OCI index must have two to eight manifests.",
    };
    vec![blobs, manifest, metadata, children]
}

#[test]
fn an_archive_over_a_count_or_size_limit_is_refused_and_one_just_under_it_is_copied() {
    for row in rows() {
        let rig = Rig::new("limits");
        let control = row.control.rebuilt().bytes();
        let outcome = rig.push(&Job::new(&control).attested());
        assert!(
            outcome.result.is_ok(),
            "control {}: {}",
            row.label,
            outcome.report()
        );

        let rig = Rig::new("limits-over");
        let over = row.over.rebuilt().bytes();
        let outcome = rig.push(&Job::new(&over).attested());
        assert_eq!(outcome.result, Err(row.message.to_owned()), "{}", row.label);
        assert_eq!(rig.requests(), 0, "{}", row.label);
        assert_eq!(outcome.output, "", "{}", row.label);
    }
}

fn write_sparse(path: &Path, sizes: &[u64], dangling: Option<u64>) {
    let mut file = File::create(path).unwrap_or_else(|e| unreachable!("{e}"));
    let all: Vec<u64> = sizes.iter().copied().chain(dangling).collect();
    for (position, size) in all.iter().enumerate() {
        let name = format!("blobs/sha256/{position:0>64}");
        let length = usize::try_from(*size).unwrap_or(usize::MAX);
        file.write_all(&header_mode(&name, length, b'0', 0o644))
            .unwrap_or_else(|e| unreachable!("{e}"));
        if position < sizes.len() {
            file.seek(SeekFrom::Current(
                i64::try_from(size.div_ceil(512) * 512).unwrap_or(i64::MAX),
            ))
            .unwrap_or_else(|e| unreachable!("{e}"));
        }
    }
    if dangling.is_none() {
        file.write_all(&[0; 1024])
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
}

fn archive_sha(path: &Path) -> String {
    let mut hashing = Hashing::new(
        File::open(path).unwrap_or_else(|e| unreachable!("{e}")),
        u64::MAX,
    );
    std::io::copy(&mut hashing, &mut std::io::sink()).unwrap_or_else(|e| unreachable!("{e}"));
    hashing.finish().0
}

pub(super) fn sparse_blob(path: &Path, size: u64) -> String {
    write_sparse(path, &[size], None);
    archive_sha(path)
}

#[test]
fn a_blob_over_one_gibibyte_is_refused_before_any_request() {
    let rig = Rig::new("blob-gib");
    let path = rig.path("big.tar");
    let sha = sparse_blob(&path, GIB + 1);
    let outcome = rig.push_path(&Job::new(&[]).attested().pinned_to(&sha), &path);
    assert_eq!(
        outcome.result,
        Err("OCI archive entry exceeds its size limit.".to_owned())
    );
    assert_eq!(rig.requests(), 0);
    assert_eq!(outcome.output, "");
    fs::remove_file(&path).ok();
}

#[test]
fn an_archive_whose_blobs_total_over_four_gibibytes_is_refused_before_any_request() {
    let rig = Rig::new("total-gib");
    let path = rig.path("total.tar");
    let content = "OCI archive content exceeds its size limit.";

    write_sparse(&path, &[GIB, GIB, GIB, GIB / 2], Some(GIB));
    let declared = rig.seal_path(&Job::new(&[]).attested(), &path);
    assert_eq!(
        declared.result,
        Err(content.to_owned()),
        "a fifth blob that would take the content past four GiB"
    );

    write_sparse(&path, &[GIB; 4], None);
    let long_file = rig.seal_path(&Job::new(&[]).attested(), &path);
    assert_eq!(
        long_file.result,
        Err("OCI archive exceeds its file size limit.".to_owned()),
        "four GiB of content and its tar headers make the file longer than four GiB"
    );
    let stream = scan(File::open(&path).unwrap_or_else(|e| unreachable!("{e}")));
    assert_eq!(
        stream.map(|_| ()).map_err(|e| e.to_string()),
        Err(content.to_owned()),
        "a reader that is not a file stops at four GiB read"
    );
    assert_eq!(declared.output, "");
    assert_eq!(long_file.output, "");
    assert_eq!(rig.requests(), 0);
    fs::remove_file(&path).ok();
}

/// Layers are unreadable statements, so any read would fail with another message.
fn unread_layers(count: usize) -> Model {
    let mut model = Model::real();
    let template = model.att_layers[0].0.clone();
    model.att_layers = (0..count)
        .map(|n| (template.clone(), format!("unread-{n}").into_bytes()))
        .collect();
    model
}

fn refused_with(model: &Model, message: &str, label: &str) {
    let bytes = model.rebuilt().bytes();
    let rig = Rig::new("attestation-layers");
    let outcome = rig.push(&Job::new(&bytes).attested());
    assert_eq!(outcome.result, Err(message.to_owned()), "{label}");
    assert_eq!(rig.requests(), 0, "{label}");
    assert_eq!(outcome.output, "", "{label}");
}

#[test]
fn an_attestation_manifest_over_eight_layers_is_refused_before_any_statement_is_read() {
    refused_with(
        &unread_layers(9),
        "OCI attestation manifest has too many layers.",
        "nine layers",
    );
    refused_with(
        &unread_layers(8),
        "OCI attestation statement JSON has an incorrect format.",
        "eight layers reach the statement reads",
    );
}

#[test]
fn an_attestation_layer_listed_twice_is_refused_before_any_statement_is_read() {
    let mut model = unread_layers(1);
    model.att_layers.push(model.att_layers[0].clone());
    refused_with(
        &model,
        "OCI attestation manifest repeats a layer descriptor.",
        "one descriptor twice",
    );
}
