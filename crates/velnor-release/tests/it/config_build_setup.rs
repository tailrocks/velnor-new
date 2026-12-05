// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_release::{ReleaseError, ReleaseFiles, ReleasePlan};

use crate::fixture::{TestResult, files, refusal};

const SCRIPT: &str = "ci/native-libs.sh";
const GNU_LINUX: &str = "target = \"gnu\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\nbuild_setup = \"ci/native-libs.sh\"\n";

fn set(paths: &[&str]) -> Option<BTreeSet<String>> {
    Some(paths.iter().map(|path| (*path).to_owned()).collect())
}

fn repository(binary: &str, tracked: Option<&[&str]>) -> ReleaseFiles {
    let mut files = files();
    files.release_toml = Some(format!("[[binaries]]\npackage = \"app\"\n{binary}"));
    files.git_tracked_paths = tracked.and_then(set);
    files
}

fn refused(binary: &str) -> Option<ReleaseError> {
    refusal(&repository(binary, Some(&[SCRIPT])))
}

fn invalid(value: &str) -> Option<ReleaseError> {
    Some(ReleaseError::InvalidBuildSetup {
        package: "app".to_owned(),
        value: value.to_owned(),
    })
}

fn not_tracked() -> Option<ReleaseError> {
    Some(ReleaseError::BuildSetupNotTracked {
        package: "app".to_owned(),
        value: SCRIPT.to_owned(),
    })
}

fn needs_gnu() -> Option<ReleaseError> {
    Some(ReleaseError::BuildSetupNeedsGnu {
        package: "app".to_owned(),
    })
}

fn needs_linux() -> Option<ReleaseError> {
    Some(ReleaseError::BuildSetupNeedsLinux {
        package: "app".to_owned(),
    })
}

#[test]
fn a_tracked_script_on_a_linux_gnu_entry_is_accepted_and_stored() -> TestResult {
    for binary in [
        GNU_LINUX,
        "format = \"raw\"\nbuild_setup = \"ci/native-libs.sh\"\n",
    ] {
        let plan = ReleasePlan::read(&repository(binary, Some(&[SCRIPT])))?;
        assert_eq!(
            plan.binaries[0].build_setup.as_deref(),
            Some(SCRIPT),
            "{binary}"
        );
    }
    let absent = ReleasePlan::read(&repository("target = \"gnu\"\n", Some(&[SCRIPT])))?;
    assert_eq!(absent.binaries[0].build_setup, None);
    Ok(())
}

#[test]
fn build_setup_refusals_follow_the_documented_order() {
    let setup = |path: &str| format!("target = \"gnu\"\nbuild_setup = {path:?}\n");
    for path in ["/abs.sh", "../x.sh", "ci/a..b.sh", "ci/a b.sh", "-x.sh", ""] {
        assert_eq!(refused(&setup(path)), invalid(path), "{path:?}");
    }
    assert_eq!(
        refused(&setup("${{ matrix.x }}")),
        Some(ReleaseError::ExpressionInValue {
            key: "binaries.build_setup".to_owned(),
            value: "${{ matrix.x }}".to_owned(),
        })
    );
    let table = [
        ("build_setup = \"ci/native-libs.sh\"\n", needs_gnu()),
        (
            "target = \"musl\"\nbuild_setup = \"ci/native-libs.sh\"\n",
            needs_gnu(),
        ),
        (
            "platforms = [\"macos-arm64\"]\nbuild_setup = \"ci/native-libs.sh\"\n",
            needs_linux(),
        ),
        (
            "target = \"musl\"\nplatforms = [\"macos-arm64\"]\nbuild_setup = \"ci/native-libs.sh\"\n",
            needs_linux(),
        ),
    ];
    for (binary, want) in table {
        assert_eq!(refused(binary), want, "{binary}");
    }
}

#[test]
fn a_script_that_is_not_a_tracked_regular_file_is_refused() {
    let mut cargo_discovered = repository(GNU_LINUX, Some(&[]));
    cargo_discovered.tracked_paths = set(&[SCRIPT]);
    let mut symlink = repository(GNU_LINUX, Some(&[SCRIPT]));
    symlink.symlinks = BTreeSet::from([SCRIPT.to_owned()]);
    let mut gitlink = repository(GNU_LINUX, Some(&[SCRIPT]));
    gitlink.gitlinks = BTreeSet::from([SCRIPT.to_owned()]);
    let cases = [
        ("untracked", repository(GNU_LINUX, Some(&["ci/other.sh"]))),
        ("only in tracked_paths", cargo_discovered),
        ("no tracking data", repository(GNU_LINUX, None)),
        ("symlink", symlink),
        ("gitlink", gitlink),
    ];
    for (name, files) in cases {
        assert_eq!(refusal(&files), not_tracked(), "{name}");
    }
}
