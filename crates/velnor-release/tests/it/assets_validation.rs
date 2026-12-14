// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{AssetProblem, ReleaseError, ReleasePlan, ReleaseRunners};

use crate::assets::read_plan;
use crate::fixture::{PLZ, files};

fn read_with_mode(
    release_toml: &str,
    runners: ReleaseRunners,
) -> Result<ReleasePlan, ReleaseError> {
    let mut repo = files();
    repo.release_plz_toml.insert(
        ".".to_owned(),
        PLZ.replacen("name = \"app\"\n", "name = \"app\"\nrelease = false\n", 1),
    );
    repo.runners = runners;
    repo.release_toml = Some(release_toml.to_owned());
    ReleasePlan::read(&repo)
}

#[test]
fn rejects_version_templated_binary_collisions_and_allows_non_colliding_names() {
    let archive_toml = concat!(
        "family_tag = \"tools-v{{ version }}\"\n",
        "[[binaries]]\npackage = \"app\"\nasset_name = \"app-{{ version }}-{{ platform }}\"\nplatforms = [\"linux-x64\"]\n",
        "[[assets]]\nname = \"macos-app\"\nfile = \"dist/app-1.0.0-linux-x64.tar.gz\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n",
    );
    assert_eq!(
        read_plan(archive_toml, "", ""),
        Err(ReleaseError::InvalidAsset(
            "macos-app".to_owned(),
            AssetProblem::CollidesWithBinary("app-1.0.0-linux-x64.tar.gz".to_owned()),
        ))
    );

    for (file, expected) in [
        ("dist/app-2.3.4-linux-x64", "app-2.3.4-linux-x64"),
        (
            "dist/app-1.0.0-linux-x64.sha256",
            "app-1.0.0-linux-x64.sha256",
        ),
        (
            "dist/app-2.3.4-linux-x64.provenance.json",
            "app-2.3.4-linux-x64.provenance.json",
        ),
    ] {
        let raw_toml = format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nformat = \"raw\"\nasset_name = \"app-{{{{ version }}}}-{{{{ platform }}}}\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"{file}\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
        );
        assert_eq!(
            read_plan(&raw_toml, "", ""),
            Err(ReleaseError::InvalidAsset(
                "macos-app".to_owned(),
                AssetProblem::CollidesWithBinary(expected.to_owned()),
            )),
            "{file}"
        );
    }

    for file in [
        "dist/app-macos.zip",
        "dist/app-1.0.0-macos-arm64.tar.gz",
        "dist/app--linux-x64.tar.gz",
    ] {
        let ok_toml = format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"app\"\nasset_name = \"app-{{{{ version }}}}-{{{{ platform }}}}\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"{file}\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
        );
        assert!(read_plan(&ok_toml, "", "").is_ok(), "{file}");
    }
}

#[test]
fn repeated_version_placeholders_match_in_linear_time() {
    let repeated = "{{ version }}".repeat(7);
    let collision_toml = format!(
        "family_tag = \"tools-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"app\"\nasset_name = \"a-{{{{ platform }}}}-{repeated}\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/a-linux-x64-1234567.tar.gz\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
    );
    assert_eq!(
        read_plan(&collision_toml, "", ""),
        Err(ReleaseError::InvalidAsset(
            "macos-app".to_owned(),
            AssetProblem::CollidesWithBinary("a-linux-x64-1234567.tar.gz".to_owned()),
        ))
    );

    let long_non_match = format!("dist/a-linux-x64-{}.zip", "x".repeat(120));
    let fast_toml = format!(
        "family_tag = \"tools-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"app\"\nasset_name = \"a-{{{{ platform }}}}-{repeated}\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"{long_non_match}\"\nruns_on = \"macos-26\"\nrun = [\"echo ok\"]\n"
    );
    assert!(read_plan(&fast_toml, "", "").is_ok());
}

#[test]
fn rejects_windows_runners_across_runner_modes_and_accepts_linux_macos() {
    for label in [
        "windows-2025",
        "windows-latest",
        "windows-11-arm",
        "Windows-2022",
        "windows11-runner",
        "win-x64",
    ] {
        let toml = format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app.zip\"\nruns_on = \"{label}\"\nrun = [\"echo ok\"]\n"
        );
        assert_eq!(
            read_with_mode(&toml, ReleaseRunners::Ubuntu2604),
            Err(ReleaseError::InvalidAsset(
                "macos-app".to_owned(),
                AssetProblem::UnsupportedRunnerOs(label.to_owned()),
            )),
            "{label}"
        );
    }

    let below_gate = "family_tag = \"tools-v{{ version }}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app.zip\"\nruns_on = \"windows-2025\"\nrun = [\"echo ok\"]\n";
    assert_eq!(
        read_with_mode(below_gate, ReleaseRunners::BelowHelperGate),
        Err(ReleaseError::InvalidAsset(
            "macos-app".to_owned(),
            AssetProblem::UnsupportedRunnerOs("windows-2025".to_owned()),
        ))
    );

    for label in ["ubuntu-26.04", "macos-26", "darwin-arm64"] {
        let toml = format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[assets]]\nname = \"macos-app\"\nfile = \"dist/app.zip\"\nruns_on = \"{label}\"\nrun = [\"echo ok\"]\n"
        );
        assert!(
            read_with_mode(&toml, ReleaseRunners::Ubuntu2604).is_ok(),
            "{label}"
        );
    }
}
