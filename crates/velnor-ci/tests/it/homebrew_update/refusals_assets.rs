// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{ElfError, UpdateError};
use velnor_ci::macho::MachoError;
use velnor_release::ReleaseTarget;

use super::refusals::{refused, without_calls};
use super::world::{World, archive_of, config, elf, platforms};

#[test]
fn a_binary_newer_than_the_deployment_target_of_the_formula_is_refused() {
    let formula = config(
        "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\nmacos_deployment_target = \"10.13\"\n",
        "macos-x64 = \"widget-x86_64-apple-darwin.tar.gz\"\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n",
    );
    let mut world = World::new(formula, "v1.0.0", "1.0.0");
    world.files.insert(
        "Cargo.toml".to_owned(),
        "[package]\nname = \"widget\"\ndescription = \"Widget.\"\nhomepage = \"https://example.test\"\nlicense = \"MIT\"\n"
            .to_owned(),
    );
    let failure = refused(&world);
    assert!(
        matches!(
            failure.error,
            UpdateError::Macho {
                failure: MachoError::TooNew { .. },
                ..
            }
        ),
        "{:?}",
        failure.error
    );
}

#[test]
fn an_asset_name_that_is_not_a_plain_archive_name_is_refused_before_any_request() {
    let mut formula = config(
        "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n",
        &platforms("widget"),
    );
    for template in ["../evil.tar.gz", "dir/widget.tar.gz", "widget.zip"] {
        formula
            .assets
            .insert(ReleaseTarget::LinuxX64, template.to_owned());
        let world = World::new(formula.clone(), "v1.0.0", "1.0.0");
        let failure = refused(&world);
        assert_eq!(
            failure.error,
            UpdateError::InvalidAssetName {
                formula: "widget".to_owned(),
                asset: template.to_owned(),
            },
            "{template}"
        );
        without_calls(&failure);
    }
}

#[test]
fn a_linux_binary_of_another_machine_or_no_elf_at_all_is_refused() {
    let table = [
        (
            "an x86_64 binary in the arm64 archive",
            ReleaseTarget::LinuxArm64,
            elf(0x3e),
            ElfError::Machine { found: 0x3e },
        ),
        (
            "an arm64 binary in the x86_64 archive",
            ReleaseTarget::LinuxX64,
            elf(0xb7),
            ElfError::Machine { found: 0xb7 },
        ),
        (
            "a script",
            ReleaseTarget::LinuxX64,
            b"#!/bin/sh\nexit 0\n".to_vec(),
            ElfError::NotElf,
        ),
        (
            "a truncated header",
            ReleaseTarget::LinuxX64,
            elf(0x3e)[..10].to_vec(),
            ElfError::NotElf,
        ),
    ];
    for (case, target, binary, expected) in table {
        let mut world = World::taskrock();
        world
            .bodies
            .insert(world.id_of(target), archive_of("taskrock", &binary, 0o755));
        world.publish();
        let failure = refused(&world);
        assert!(
            matches!(&failure.error, UpdateError::Elf { failure, .. } if *failure == expected),
            "{case}: {:?}",
            failure.error
        );
    }
}
