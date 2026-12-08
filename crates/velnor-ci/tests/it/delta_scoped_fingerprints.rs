// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use crate::delta_freshness::{Fixture, assert_units};

type ConfigurationAudit = (std::process::Output, PathBuf, bool, bool, String);

const CLI_TEST: &str = "#[cfg(feature = \"alt\")]\n#[path = \"alt.rs\"]\nmod alt;\n#[test]\nfn selected_configuration() {\n    #[cfg(feature = \"alt\")]\n    assert_eq!(alt::value(), 2);\n    #[cfg(not(feature = \"alt\"))]\n    assert_eq!(1, 1);\n}\n";
const CHANGED_CLI_TEST: &str = "#[cfg(feature = \"alt\")]\n#[path = \"alt.rs\"]\nmod alt;\n#[test]\nfn selected_configuration() {\n    #[cfg(feature = \"alt\")]\n    assert_eq!(alt::value(), 3);\n    #[cfg(not(feature = \"alt\"))]\n    assert_eq!(1, 1);\n}\n";

fn configuration_fixture() -> Fixture {
    let mut fixture = Fixture::unbuilt("delta-unrequested-configuration", false);
    fixture.keep_out_dir();
    for package in ["app", "peer", "spare", "local", "stable"] {
        fs::remove_dir_all(fixture.directory.join(package))
            .unwrap_or_else(|error| unreachable!("{error}"));
    }
    fixture.repo.write(".velnor/rust-ci.toml", "exclude=[]\n");
    fixture.repo.write(
        "Cargo.toml",
        "[package]\nname='app'\nversion='0.1.0'\nedition='2024'\nbuild='build.rs'\n[features]\nalt=[]\n",
    );
    fixture.repo.write(
        "build.rs",
        "fn main() { println!(\"cargo:rerun-if-changed=build.rs\"); }\n",
    );
    fixture.repo.write("tests/cli.rs", CLI_TEST);
    fixture
        .repo
        .write("tests/alt.rs", "pub fn value() -> u32 { 2 }\n");
    fixture
        .repo
        .write("src/lib.rs", "pub fn value() -> u32 { 1 }\n");
    fixture.prepare_inputs_lock();
    fixture.build_baseline(false);
    fixture
}

fn build_cli(fixture: &Fixture, alt: bool) -> std::process::Output {
    let mut arguments = vec!["test", "--package", "app", "--test", "cli", "--no-run"];
    if alt {
        arguments.extend(["--features", "alt"]);
    }
    arguments.extend(["--offline", "--message-format=json-render-diagnostics"]);
    let output = fixture.build_with(&arguments);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    output
}

fn unit_fingerprint(dep_info: &Path) -> PathBuf {
    dep_info.parent().and_then(Path::parent).map_or_else(
        || unreachable!("{}", dep_info.display()),
        |unit| unit.join("fingerprint"),
    )
}

fn cache_both_configurations(fixture: &Fixture) -> (PathBuf, PathBuf) {
    let first_dep_info = cli_dep_info(&build_cli(fixture, false));
    let second_dep_info = cli_dep_info(&build_cli(fixture, true));
    let paths = format!(
        "{}, {}",
        first_dep_info.display(),
        second_dep_info.display()
    );
    assert_ne!(
        first_dep_info, second_dep_info,
        "JSON dep-info paths: {paths}"
    );
    let target_entries = tree_entries(&fixture.directory.join("target/debug"));
    assert!(
        target_entries.contains(&first_dep_info),
        "JSON dep-info paths: {paths}; {target_entries:?}"
    );
    assert!(
        target_entries.contains(&second_dep_info),
        "JSON dep-info paths: {paths}; {target_entries:?}"
    );
    let second_fingerprint = unit_fingerprint(&second_dep_info);
    assert!(
        second_fingerprint
            .join("test-integration-test-cli.json")
            .is_file(),
        "JSON dep-info paths: {paths}; {target_entries:?}"
    );
    assert!(
        second_fingerprint.is_dir(),
        "JSON dep-info paths: {paths}; {target_entries:?}"
    );
    (first_dep_info, second_dep_info)
}

fn stage_and_apply_cli_change(fixture: &Fixture, paths: &str) {
    assert!(
        fixture
            .helper_with_env(&["inputs", "save"], "MBX_SHARE_OUT_DIR", "0")
            .0
            .status
            .success()
    );
    fixture.delta("stage");
    fixture.change("tests/cli.rs", CHANGED_CLI_TEST);
    fixture.repo.git(&["add", "tests/cli.rs"]);
    fixture.delta("apply");
    for arguments in [
        &["clippy", "--workspace", "--all-targets", "--offline"][..],
        &["build", "--workspace", "--all-targets", "--offline"][..],
    ] {
        let output = fixture.build_with(arguments);
        assert!(
            output.status.success(),
            "{}\n{}; JSON dep-info paths: {paths}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

fn rebuild_alt(fixture: &Fixture) -> (PathBuf, String) {
    let second_rebuild = build_cli(fixture, true);
    let rebuilt = cli_dep_info(&second_rebuild);
    let alt_artifact: Vec<String> = String::from_utf8_lossy(&second_rebuild.stdout)
        .lines()
        .filter(|line| line.contains("\"compiler-artifact\"") && line.contains("\"name\":\"cli\""))
        .map(str::to_owned)
        .collect();
    let fingerprint = unit_fingerprint(&rebuilt);
    assert!(
        rebuilt.is_file() && fingerprint.is_dir(),
        "PROBE after alt rebuild: dep-info exists={} fingerprint exists={}; unit entries: {:?}; artifact JSON: {alt_artifact:?}; stderr: {}",
        rebuilt.is_file(),
        fingerprint.is_dir(),
        fingerprint.parent().map(tree_entries),
        String::from_utf8_lossy(&second_rebuild.stderr)
    );
    let note = format!(
        "; rebuilt alt dep-info: {}; PROBE after alt rebuild: unit entries {:?}; artifact JSON {alt_artifact:?}",
        rebuilt.display(),
        fingerprint.parent().map(tree_entries)
    );
    (rebuilt, note)
}

fn unit_state(label: &str, dep_info: &Path) -> (bool, bool, String) {
    let fingerprint = unit_fingerprint(dep_info);
    let dep_info_exists = dep_info.is_file();
    let fingerprint_exists = fingerprint.is_dir();
    let note = format!(
        "; PROBE {label}: dep-info exists={dep_info_exists} fingerprint exists={fingerprint_exists} unit entries {:?}",
        fingerprint.parent().map(tree_entries)
    );
    (dep_info_exists, fingerprint_exists, note)
}

fn configuration_audit(rebuild_both: bool) -> ConfigurationAudit {
    let fixture = configuration_fixture();
    let (first_dep_info, second_dep_info) = cache_both_configurations(&fixture);
    let mut paths = format!(
        "{}, {}",
        first_dep_info.display(),
        second_dep_info.display()
    );
    stage_and_apply_cli_change(&fixture, &paths);
    let mut checked_dep_info = second_dep_info;
    if rebuild_both {
        let (rebuilt, note) = rebuild_alt(&fixture);
        checked_dep_info = rebuilt;
        paths.push_str(&note);
    }
    let (_, _, before_audit) = unit_state("before audit", &checked_dep_info);
    paths.push_str(&before_audit);
    let output = fixture
        .helper_with_env(&["inputs", "audit"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    paths = format!(
        "{paths}; audit stdout: {}; audit stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let (dep_info_after_audit, fingerprint_after_audit, after_audit) =
        unit_state("after audit", &checked_dep_info);
    paths.push_str(&after_audit);
    (
        output,
        checked_dep_info,
        dep_info_after_audit,
        fingerprint_after_audit,
        paths,
    )
}

fn cli_dep_info(output: &std::process::Output) -> PathBuf {
    let artifacts: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| {
            message["reason"] == "compiler-artifact"
                && message["target"]["name"] == "cli"
                && message["target"]["kind"]
                    .as_array()
                    .is_some_and(|kind| kind.iter().any(|item| item == "test"))
        })
        .collect();
    assert_eq!(
        artifacts.len(),
        1,
        "{artifacts:?}\n{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let artifact = &artifacts[0];
    artifact["filenames"]
        .as_array()
        .unwrap_or_else(|| unreachable!("{artifact}"))
        .iter()
        .filter_map(serde_json::Value::as_str)
        .map(PathBuf::from)
        .find(|path| path.extension().is_some_and(|extension| extension == "d"))
        .or_else(|| {
            artifact["executable"]
                .as_str()
                .map(PathBuf::from)
                .map(|path| path.with_extension("d"))
        })
        .unwrap_or_else(|| unreachable!("{artifact}"))
}

fn tree_entries(root: &Path) -> Vec<PathBuf> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(&directory).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path.clone());
            }
            entries.push(path);
        }
    }
    entries
}

#[test]
fn audit_ignores_dep_info_of_an_invalidated_unrebuilt_configuration() {
    let (output, _, dep_info_after_audit, fingerprint_after_audit, paths) =
        configuration_audit(false);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{stderr}; JSON dep-info paths: {paths}"
    );
    assert!(!fingerprint_after_audit, "JSON dep-info paths: {paths}");
    assert!(dep_info_after_audit, "JSON dep-info paths: {paths}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("reads from"),
        "{}; JSON dep-info paths: {paths}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn audit_refuses_dep_info_outside_the_invalidation_receipt() {
    let fixture = configuration_fixture();
    let (first_dep_info, second_dep_info) = cache_both_configurations(&fixture);
    let paths = format!(
        "{}, {}",
        first_dep_info.display(),
        second_dep_info.display()
    );
    stage_and_apply_cli_change(&fixture, &paths);
    let hash = "f00dbabe12345678";
    let orphan = fixture
        .directory
        .join(format!("target/debug/build/app/{hash}/out/x-{hash}.d"));
    fs::create_dir_all(orphan.parent().unwrap_or_else(|| unreachable!()))
        .unwrap_or_else(|error| unreachable!("{error}"));
    fs::write(&orphan, "").unwrap_or_else(|error| unreachable!("{error}"));
    let output = fixture
        .helper_with_env(&["inputs", "audit"], "MBX_SHARE_OUT_DIR", "0")
        .0;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "{stderr}; orphan: {}",
        orphan.display()
    );
    assert!(
        stderr.contains(&format!(
            "{} belongs to a unit with no fingerprint, so no build-script run can be matched to it",
            orphan.display()
        )),
        "{stderr}; orphan: {}",
        orphan.display()
    );
}

#[test]
fn audit_accepts_after_each_cached_configuration_is_rebuilt() {
    let (output, dep_info, dep_info_after_audit, fingerprint_after_audit, paths) =
        configuration_audit(true);
    assert!(
        output.status.success(),
        "{}; JSON dep-info paths: {paths}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        dep_info_after_audit,
        "rebuilt dep-info is missing: {dep_info:?}; JSON dep-info paths: {paths}"
    );
    assert!(
        fingerprint_after_audit,
        "rebuilt sibling fingerprint directory is missing for {dep_info:?}; JSON dep-info paths: {paths}"
    );
}

fn restored_after(path: &str, contents: &str) -> Fixture {
    let mut fixture = Fixture::unbuilt("delta-scoped-fingerprints", false);
    fixture.repo.write("docs/setup.md", "one\n");
    fixture.build_baseline(false);
    fixture.incomplete_watchsets(false);
    fixture.change(path, contents);
    fixture.restore();
    fixture
}

#[test]
fn a_docs_only_change_keeps_every_path_package_fingerprint() {
    let fixture = restored_after("docs/setup.md", "two\n");
    assert_units(
        &fixture.build(),
        &[],
        &["app", "peer", "spare", "local", "stable"],
    );
}

#[test]
fn a_source_change_keeps_the_fingerprints_of_the_members_it_does_not_reach() {
    let fixture = restored_after("app/src/lib.rs", "pub fn value() -> u32 { 3 }\n");
    assert_units(
        &fixture.build(),
        &["app", "peer", "local", "stable"],
        &["spare"],
    );
}

#[test]
fn a_member_built_from_a_file_outside_the_root_is_recompiled_when_that_file_changes() {
    let mut fixture = Fixture::unbuilt("delta-outside-lib", true);
    fixture.repo.write(
        "nested/spare/Cargo.toml",
        "[package]\nname='spare'\nversion='0.1.0'\nedition='2024'\n[lib]\npath='../../outer/src/lib.rs'\n",
    );
    fixture.build_baseline(true);
    fixture.incomplete_watchsets(false);
    fixture.change("../outer/src/lib.rs", "pub fn value() -> u32 { 2 }\n");
    fixture.restore();
    assert_units(&fixture.build(), &["spare"], &[]);
}

#[test]
fn a_target_that_matches_no_root_invalidates_every_fingerprint() {
    let mut fixture = Fixture::unbuilt("delta-no-root", false);
    fixture.repo.write(
        ".cargo/config.toml",
        "[build]\njobs=2\ntarget-dir='elsewhere'\n",
    );
    fixture.repo.write("docs/setup.md", "one\n");
    fixture.build_baseline(false);
    fixture.incomplete_watchsets(false);
    fixture.change("docs/setup.md", "two\n");
    fixture.restore();
    assert_units(
        &fixture.build(),
        &["app", "peer", "spare", "local", "stable"],
        &[],
    );
}
