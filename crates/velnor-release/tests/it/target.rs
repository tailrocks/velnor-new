// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{Libc, ReleaseRunners, ReleaseTarget};

#[test]
fn release_target_names_runners_and_triples() {
    for (target, suffix, linux, runner, musl, gnu) in [
        (
            ReleaseTarget::LinuxX64,
            "linux-x64",
            true,
            "ubuntu-26.04",
            "x86_64-unknown-linux-musl",
            "x86_64-unknown-linux-gnu",
        ),
        (
            ReleaseTarget::LinuxArm64,
            "linux-arm64",
            true,
            "ubuntu-26.04-arm",
            "aarch64-unknown-linux-musl",
            "aarch64-unknown-linux-gnu",
        ),
        (
            ReleaseTarget::MacosArm64,
            "macos-arm64",
            false,
            "ubuntu-26.04",
            "aarch64-apple-darwin",
            "aarch64-apple-darwin",
        ),
        (
            ReleaseTarget::MacosX64,
            "macos-x64",
            false,
            "ubuntu-26.04",
            "x86_64-apple-darwin",
            "x86_64-apple-darwin",
        ),
    ] {
        assert_eq!(target.file_suffix(), suffix);
        assert_eq!(ReleaseTarget::parse(suffix), Some(target));
        assert_eq!(target.is_linux(), linux);
        assert_eq!(target.runner(ReleaseRunners::Ubuntu2604), runner);
        assert_eq!(
            target.runner(ReleaseRunners::BelowHelperGate),
            runner.replacen("26.04", "24.04", 1)
        );
        assert_eq!(target.triple(Libc::Musl), musl);
        assert_eq!(target.triple(Libc::Gnu), gnu);
    }
    for name in ["linux-amd64", "macos-x86", "", "Linux-X64"] {
        assert_eq!(ReleaseTarget::parse(name), None);
    }
}

#[test]
fn the_hosted_runner_follows_the_gate() {
    assert_eq!(ReleaseRunners::Ubuntu2604.hosted(), "ubuntu-26.04");
    assert_eq!(
        ReleaseRunners::BelowHelperGate.hosted(),
        format!("ubuntu-{}", "latest")
    );
}

#[test]
fn build_path_matches_target_and_libc() -> Result<(), Box<dyn std::error::Error>> {
    use velnor_release::{BuildPath, ReleasePlan};

    for (libc, expected_linux) in [
        (Libc::Musl, BuildPath::Zigbuild),
        (Libc::Gnu, BuildPath::Native),
    ] {
        let mut files = crate::fixture::files();
        let target = if libc == Libc::Musl { "musl" } else { "gnu" };
        files.release_toml = Some(format!(
            "[[binaries]]\npackage = \"app\"\ntarget = \"{target}\"\n"
        ));
        let plan = ReleasePlan::read(&files)?;
        let binary = &plan.binaries[0];
        for target in [ReleaseTarget::LinuxX64, ReleaseTarget::LinuxArm64] {
            assert_eq!(binary.build_path(target), expected_linux);
        }
        for target in [ReleaseTarget::MacosArm64, ReleaseTarget::MacosX64] {
            assert_eq!(binary.build_path(target), BuildPath::Zigbuild);
        }
    }
    Ok(())
}
