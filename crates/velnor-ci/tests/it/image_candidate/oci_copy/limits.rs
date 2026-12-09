// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

use serde_json::{Value, json};
use velnor_ci::image_candidate::hashing::Hashing;

use super::archive::Model;
use super::harness::{Job, Rig};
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

pub(super) fn sparse_blob(path: &Path, size: u64) -> String {
    let name = format!("blobs/sha256/{}", "0".repeat(64));
    let mut file = File::create(path).unwrap_or_else(|e| unreachable!("{e}"));
    let header = header_mode(
        &name,
        usize::try_from(size).unwrap_or(usize::MAX),
        b'0',
        0o644,
    );
    file.write_all(&header)
        .unwrap_or_else(|e| unreachable!("{e}"));
    file.seek(SeekFrom::Current(
        i64::try_from(size.div_ceil(512) * 512).unwrap_or(i64::MAX),
    ))
    .unwrap_or_else(|e| unreachable!("{e}"));
    file.write_all(&[0; 1024])
        .unwrap_or_else(|e| unreachable!("{e}"));
    drop(file);
    let mut hashing = Hashing::new(
        File::open(path).unwrap_or_else(|e| unreachable!("{e}")),
        u64::MAX,
    );
    std::io::copy(&mut hashing, &mut std::io::sink()).unwrap_or_else(|e| unreachable!("{e}"));
    hashing.finish().0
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
