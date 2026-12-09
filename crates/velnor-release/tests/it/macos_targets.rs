// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{
    BinaryPlan, BuildPath, MACOS_RUNNER, MacosDeploymentTargetError, MacosVersion, ReleaseError,
    ReleasePlan, ReleaseRunners, ReleaseTarget, validate_macos_deployment_target,
};

use crate::fixture::{TestResult, files, refusal};

fn read(binary: &str) -> Result<ReleasePlan, ReleaseError> {
    let mut files = files();
    files.release_toml = Some(format!("[[binaries]]\npackage = \"app\"\n{binary}"));
    ReleasePlan::read(&files)
}

fn plan_of(binary: &str) -> Result<BinaryPlan, Box<dyn std::error::Error>> {
    read(binary)?
        .binaries
        .into_iter()
        .next()
        .ok_or_else(|| "no binary planned".into())
}

fn refused(binary: &str) -> Option<ReleaseError> {
    let mut files = files();
    files.release_toml = Some(format!("[[binaries]]\npackage = \"app\"\n{binary}"));
    refusal(&files)
}

fn version(major: u16, minor: u8) -> MacosVersion {
    MacosVersion { major, minor }
}

#[test]
fn macos_x64_is_a_platform_that_default_platforms_do_not_select() -> TestResult {
    for target in [
        ReleaseTarget::LinuxX64,
        ReleaseTarget::LinuxArm64,
        ReleaseTarget::MacosArm64,
        ReleaseTarget::MacosX64,
    ] {
        assert!(ReleaseTarget::ALL.contains(&target), "{target:?}");
    }
    assert_eq!(
        plan_of("")?.platforms,
        [
            ReleaseTarget::LinuxX64,
            ReleaseTarget::LinuxArm64,
            ReleaseTarget::MacosArm64
        ]
    );
    let intel = plan_of("platforms = [\"macos-x64\", \"linux-x64\"]\n")?;
    assert_eq!(
        intel.platforms,
        [ReleaseTarget::MacosX64, ReleaseTarget::LinuxX64]
    );
    assert_eq!(
        ReleaseTarget::MacosX64.triple(velnor_release::Libc::Gnu),
        "x86_64-apple-darwin"
    );
    assert_eq!(
        ReleaseTarget::MacosX64.triple(velnor_release::Libc::Musl),
        "x86_64-apple-darwin"
    );
    assert_eq!(ReleaseTarget::MacosX64.file_suffix(), "macos-x64");
    assert!(!ReleaseTarget::MacosX64.is_linux());
    assert!(ReleaseTarget::MacosX64.is_macos());
    Ok(())
}

#[test]
fn absent_macos_keys_default_to_the_shared_minimum_and_no_macos_runner() -> TestResult {
    let binary = plan_of("")?;
    assert_eq!(binary.macos_deployment_target, "11.0");
    assert!(!binary.macos_runner);
    let set = plan_of("macos_deployment_target = \"12.3\"\nmacos_runner = true\n")?;
    assert_eq!(set.macos_deployment_target, "12.3");
    assert!(set.macos_runner);
    Ok(())
}

#[test]
fn a_deployment_target_that_is_not_major_dot_minor_is_refused() {
    for value in ["11", "11.0.1", "eleven", "9.0", " 11.0", "11.", "011.0"] {
        let error = refused(&format!("macos_deployment_target = \"{value}\"\n"));
        assert!(
            matches!(&error, Some(ReleaseError::InvalidDeploymentTarget { package, value: seen }) if package == "app" && seen == value),
            "{value:?}: {error:?}"
        );
    }
    let message = refused("macos_deployment_target = \"11\"\n").map(|error| error.to_string());
    assert_eq!(
        message.as_deref(),
        Some(
            ".velnor/release.toml: binary app has macos_deployment_target \"11\", which must look like \"11.0\""
        )
    );
}

#[test]
fn an_expression_in_the_deployment_target_is_refused() {
    let error = refused("macos_deployment_target = \"${{ github.sha }}\"\n");
    assert!(
        matches!(&error, Some(ReleaseError::ExpressionInValue { key, .. }) if key == "binaries.macos_deployment_target"),
        "{error:?}"
    );
}

#[test]
fn a_deployment_target_below_the_minimum_of_a_selected_platform_is_refused() {
    for (platforms, value, minimum) in [
        ("[\"macos-arm64\"]", "10.15", version(11, 0)),
        ("[\"linux-x64\", \"macos-arm64\"]", "10.15", version(11, 0)),
        ("[\"macos-arm64\", \"macos-x64\"]", "10.12", version(11, 0)),
        ("[\"macos-x64\"]", "10.11", version(10, 12)),
    ] {
        let error = refused(&format!(
            "platforms = {platforms}\nmacos_deployment_target = \"{value}\"\n"
        ));
        assert!(
            matches!(&error, Some(ReleaseError::DeploymentTargetBelowMinimum { value: seen, minimum: lowest, .. }) if seen == value && *lowest == minimum),
            "{platforms} {value}: {error:?}"
        );
    }
    let message = refused("platforms = [\"macos-x64\"]\nmacos_deployment_target = \"10.11\"\n")
        .map(|error| error.to_string());
    assert_eq!(
        message.as_deref(),
        Some(
            ".velnor/release.toml: binary app has macos_deployment_target \"10.11\", which must be at least 10.12 for its selected macOS platforms"
        )
    );
}

#[test]
fn a_deployment_target_at_or_above_the_minimum_is_accepted() -> TestResult {
    for (platforms, value) in [
        ("[\"macos-arm64\"]", "11.0"),
        ("[\"macos-x64\"]", "10.12"),
        ("[\"macos-x64\"]", "10.15"),
        ("[\"macos-arm64\", \"macos-x64\"]", "12.0"),
    ] {
        let binary = plan_of(&format!(
            "platforms = {platforms}\nmacos_deployment_target = \"{value}\"\n"
        ))?;
        assert_eq!(binary.macos_deployment_target, value);
    }
    Ok(())
}

#[test]
fn the_shared_check_orders_versions_numerically_and_ignores_linux_targets() {
    let arm = [ReleaseTarget::MacosArm64];
    let intel = [ReleaseTarget::MacosX64];
    assert_eq!(
        validate_macos_deployment_target("10.15", arm),
        Err(MacosDeploymentTargetError::BelowMinimum {
            minimum: version(11, 0)
        })
    );
    assert_eq!(
        validate_macos_deployment_target(
            "10.15",
            [
                ReleaseTarget::LinuxX64,
                ReleaseTarget::MacosArm64,
                ReleaseTarget::MacosX64
            ]
        ),
        Err(MacosDeploymentTargetError::BelowMinimum {
            minimum: version(11, 0)
        })
    );
    assert_eq!(
        validate_macos_deployment_target("10.11", intel),
        Err(MacosDeploymentTargetError::BelowMinimum {
            minimum: version(10, 12)
        })
    );
    assert_eq!(
        validate_macos_deployment_target("10.15", intel),
        Ok(version(10, 15))
    );
    assert_eq!(
        validate_macos_deployment_target("11.0", arm),
        Ok(version(11, 0))
    );
    assert_eq!(
        validate_macos_deployment_target("10.12", intel),
        Ok(version(10, 12))
    );
    assert_eq!(
        validate_macos_deployment_target("1.0", intel),
        Err(MacosDeploymentTargetError::Invalid)
    );
    assert_eq!(
        validate_macos_deployment_target("10.9", [ReleaseTarget::LinuxX64]),
        Ok(version(10, 9))
    );
    assert_eq!(
        validate_macos_deployment_target("10.9", []),
        Ok(version(10, 9))
    );
}

#[test]
fn the_macos_keys_need_a_macos_platform() {
    let linux = "platforms = [\"linux-x64\", \"linux-arm64\"]\n";
    let error = refused(&format!("{linux}macos_deployment_target = \"11.0\"\n"));
    assert!(
        matches!(&error, Some(ReleaseError::DeploymentTargetNeedsMacos { package }) if package == "app"),
        "{error:?}"
    );
    assert_eq!(
        error.map(|error| error.to_string()).as_deref(),
        Some(
            ".velnor/release.toml: binary app sets macos_deployment_target, which needs a macos platform"
        )
    );
    let error = refused(&format!("{linux}macos_runner = true\n"));
    assert!(
        matches!(&error, Some(ReleaseError::MacosRunnerNeedsMacos { package }) if package == "app"),
        "{error:?}"
    );
    assert_eq!(
        error.map(|error| error.to_string()).as_deref(),
        Some(".velnor/release.toml: binary app sets macos_runner, which needs a macos platform")
    );
    assert_eq!(refused(&format!("{linux}macos_runner = false\n")), None);
}

#[test]
fn the_runner_and_the_build_path_follow_macos_runner() -> TestResult {
    let all = "platforms = [\"linux-x64\", \"linux-arm64\", \"macos-arm64\", \"macos-x64\"]\n";
    for (extra, native) in [("", false), ("macos_runner = true\n", true)] {
        let binary = plan_of(&format!("{all}{extra}"))?;
        for target in [ReleaseTarget::MacosArm64, ReleaseTarget::MacosX64] {
            assert_eq!(binary.on_macos_runner(target), native, "{target:?}");
            for (runners, version) in [
                (ReleaseRunners::Ubuntu2604, "26.04"),
                (ReleaseRunners::BelowHelperGate, "24.04"),
            ] {
                let linux = format!("ubuntu-{version}");
                assert_eq!(
                    binary.runner(target, runners),
                    if native { MACOS_RUNNER } else { linux.as_str() },
                    "{target:?} {runners:?}"
                );
            }
            assert_eq!(
                binary.build_path(target),
                if native {
                    BuildPath::Native
                } else {
                    BuildPath::Zigbuild
                }
            );
        }
        assert!(!binary.on_macos_runner(ReleaseTarget::LinuxX64));
        assert_eq!(
            binary.runner(ReleaseTarget::LinuxX64, ReleaseRunners::Ubuntu2604),
            "ubuntu-26.04"
        );
        assert_eq!(
            binary.runner(ReleaseTarget::LinuxArm64, ReleaseRunners::Ubuntu2604),
            "ubuntu-26.04-arm"
        );
        assert_eq!(
            binary.runner(ReleaseTarget::LinuxArm64, ReleaseRunners::BelowHelperGate),
            "ubuntu-26.04-arm".replacen("26.04", "24.04", 1)
        );
        assert_eq!(
            binary.build_path(ReleaseTarget::LinuxX64),
            BuildPath::Zigbuild
        );
    }
    Ok(())
}

#[test]
fn every_macos_target_checks_the_macho_whatever_the_format_and_smoke() -> TestResult {
    for format in ["archive", "raw"] {
        for smoke in [false, true] {
            let binary = plan_of(&format!(
                "platforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\nformat = \"{format}\"\nsmoke = {smoke}\n"
            ))?;
            for target in [ReleaseTarget::MacosArm64, ReleaseTarget::MacosX64] {
                assert!(binary.checks_macho(target), "{format} {smoke}");
                assert!(binary.needs_macos_helper(target), "{format} {smoke}");
            }
            assert!(!binary.checks_macho(ReleaseTarget::LinuxX64));
            assert!(!binary.needs_macos_helper(ReleaseTarget::LinuxX64));
        }
    }
    Ok(())
}
