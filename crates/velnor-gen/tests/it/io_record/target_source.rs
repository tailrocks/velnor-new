// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const SOURCE: &[u8] = b"pub fn value() -> u32 { 1 }\n";

#[test]
fn a_recording_keeps_a_non_rust_cargo_target_source_with_its_bytes() -> TestResult {
    let sample = crate::golden::samples().join("single-crate");
    let mut view = crate::golden::load(&sample)?;
    let manifest = RepoPath::new("Cargo.toml")?;
    let source = RepoPath::new("src/lib.md")?;
    view.files.insert(
        manifest,
        b"[package]\nname = \"single-crate\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\npath = \"src/lib.md\"\n".to_vec(),
    );
    view.tracked_paths.insert(source.clone());
    view.files.insert(source.clone(), SOURCE.to_vec());
    for target in view
        .rust_metadata
        .values_mut()
        .flat_map(|metadata| &mut metadata.members)
        .flat_map(|member| &mut member.targets)
    {
        target.source = Some(source.clone());
    }
    let recording = recording_of(
        Path::new(SAMPLE_REPOSITORY),
        view,
        BTreeMap::new(),
        &mut Vec::new(),
    )?;
    assert_eq!(recording.view.get(&source).map(Vec::as_slice), Some(SOURCE));
    let scratch = Scratch::new("record-target-source")?;
    write_sample(&scratch.repo(), "demo", &recording)?;
    assert_eq!(
        fs::read(
            scratch
                .repo()
                .join("generator/samples/demo/view/src/lib.md")
        )?,
        SOURCE
    );
    Ok(())
}
