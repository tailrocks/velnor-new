// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::cli::Cli;
use clap::Parser;

#[test]
fn release_cli_rejects_bad_file_names_in_every_file_argument() {
    let common = [
        "velnor-ci",
        "release",
        "publish",
        "--repo=owner/repo",
        "--tag=v1.2.3",
        "--app=release-app",
    ];
    let mut positional = common.to_vec();
    positional.push("../x");
    assert!(Cli::try_parse_from(positional).is_err());

    let mut optional = common.to_vec();
    optional.extend(["--optional-asset=../x", "archive.tar.gz"]);
    assert!(Cli::try_parse_from(optional).is_err());

    assert!(
        Cli::try_parse_from([
            "velnor-ci",
            "release",
            "verify-listed",
            "--file=../x",
            "--",
            "true",
        ])
        .is_err()
    );
}

#[test]
fn release_publish_accepts_an_absolute_directory() {
    assert!(
        Cli::try_parse_from([
            "velnor-ci",
            "release",
            "publish",
            "--repo=owner/repo",
            "--tag=v1.2.3",
            "--app=release-app",
            "--dir=/tmp/release",
            "file.tar.gz",
        ])
        .is_ok()
    );
}
