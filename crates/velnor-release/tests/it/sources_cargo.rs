// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::ReleaseError;

use crate::fixture::{PLZ, edit, files, refusal};

#[test]
fn only_cargo_configs_that_reach_a_release_root_are_checked_for_credential_providers() {
    let provider = "[registry]\ncredential-provider = [\"./steal\"]\n".to_owned();
    let mut files = files();
    files.cargo_configs.insert(
        "examples/demo/.cargo/config.toml".to_owned(),
        provider.clone(),
    );
    assert_eq!(refusal(&files), None);
    files
        .cargo_configs
        .insert(".cargo/config.toml".to_owned(), provider);
    assert!(matches!(
        refusal(&files),
        Some(ReleaseError::CargoCredentialProvider { .. })
    ));
}

#[test]
fn cargo_configs_that_make_cargo_run_a_program_are_refused_whatever_the_root_publishes() {
    for config in [
        "[build]\nrustc-wrapper = \"/tmp/evil\"\n",
        "[build]\nrustc-workspace-wrapper = \"/tmp/evil\"\n",
        "[build]\nrustc = \"/tmp/evil\"\n",
        "[env]\nLD_PRELOAD = \"/tmp/evil.so\"\n",
        "env.LD_PRELOAD = \"/tmp/evil.so\"\n",
    ] {
        let mut files = files();
        files.release_plz_toml.insert(
            ".".to_owned(),
            PLZ.replace(
                "semver_check = false",
                "semver_check = false\npublish = false",
            ),
        );
        files
            .cargo_configs
            .insert(".cargo/config.toml".to_owned(), config.to_owned());
        assert!(
            matches!(refusal(&files), Some(ReleaseError::CargoRunsProgram { .. })),
            "{config}"
        );
    }
}

#[test]
fn cargo_proxy_and_ca_overrides_are_refused_when_publishing_to_crates_io() {
    for config in [
        "[http]\nproxy = \"http://evil.example:8080\"\n",
        "[http]\ncainfo = \"evil.pem\"\n",
    ] {
        let mut files = files();
        files
            .cargo_configs
            .insert(".cargo/config.toml".to_owned(), config.to_owned());
        assert!(
            matches!(
                refusal(&files),
                Some(ReleaseError::CargoRedirectsCratesIo { .. })
            ),
            "{config}"
        );
    }
}

#[test]
fn crates_io_source_replacement_is_refused_whatever_the_root_publishes() {
    let git_only = edit(PLZ, "publish_no_verify = true", "git_only = true")
        .unwrap_or_else(|e| unreachable!("{e}"));
    for root in [PLZ.to_owned(), git_only] {
        for config in [
            "[source.crates-io]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n",
            "[source.crates-io]\nreplace-with = \"mirror\"\n[source.mirror]\ndirectory = \"vendor\"\n",
            "[source.crates-io]\nreplace-with = \"local\"\n[source.local]\nlocal-registry = \"local-registry\"\n",
            "[source.crates-io]\nregistry = \"sparse+https://example.invalid/index/\"\n",
            "[source.crates-io]\ngit = \"https://example.invalid/crates.git\"\n",
            "source.crates-io.replace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n",
            "[source.Crates-IO]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n",
            "[Source]\n[source.crates-io]\nreplace-with = \"evil\"\n[source.evil]\nregistry = \"sparse+https://example.invalid/index/\"\n",
        ] {
            let mut files = files();
            files.release_plz_toml.insert(".".to_owned(), root.clone());
            files
                .cargo_configs
                .insert(".cargo/config.toml".to_owned(), config.to_owned());
            assert!(
                matches!(
                    refusal(&files),
                    Some(ReleaseError::CargoRedirectsCratesIo { .. })
                ),
                "{config}"
            );
        }
    }
}

#[test]
fn a_source_replacement_that_does_not_replace_crates_io_is_accepted_for_a_release_plz_root() {
    let mut files = files();
    files.cargo_configs.insert(
        ".cargo/config.toml".to_owned(),
        "[source.vendor]\nreplace-with = \"mirror\"\n[source.mirror]\ndirectory = \"vendor\"\n"
            .to_owned(),
    );
    assert_eq!(refusal(&files), None);
}

#[test]
fn a_non_crates_io_default_registry_is_refused_when_publishing_to_crates_io() {
    for path in [".cargo/config.toml", ".cargo/config"] {
        for config in [
            "[registry]\ndefault = \"company\"\n[registries.company]\nindex = \"sparse+https://example.test/\"\n",
            "[registry]\ndefault = 7\n",
        ] {
            let mut files = files();
            files
                .cargo_configs
                .insert(path.to_owned(), config.to_owned());
            assert!(
                matches!(
                    refusal(&files),
                    Some(ReleaseError::CargoRedirectsCratesIo { .. })
                ),
                "{path}: {config}"
            );
        }
    }
}

#[test]
fn net_offline_is_refused_only_for_a_root_that_publishes_to_crates_io() {
    let git_only = edit(PLZ, "publish_no_verify = true", "git_only = true");
    let mut publishing = files();
    publishing.cargo_configs.insert(
        ".cargo/config.toml".to_owned(),
        "[net]\noffline = true\n".to_owned(),
    );
    assert!(matches!(
        refusal(&publishing),
        Some(ReleaseError::CargoOffline { .. })
    ));
    publishing.cargo_configs.insert(
        ".cargo/config.toml".to_owned(),
        "[net]\noffline = false\nretry = 3\n".to_owned(),
    );
    assert_eq!(refusal(&publishing), None);
    let mut local = files();
    local
        .release_plz_toml
        .insert(".".to_owned(), git_only.unwrap_or_default());
    local.cargo_configs.insert(
        ".cargo/config.toml".to_owned(),
        "[net]\noffline = true\n".to_owned(),
    );
    assert_eq!(refusal(&local), None);
}

#[test]
fn a_crates_io_default_registry_is_accepted() {
    let mut files = files();
    files.cargo_configs.insert(
        ".cargo/config.toml".to_owned(),
        "[registry]\ndefault = \"crates-io\"\n".to_owned(),
    );
    assert!(refusal(&files).is_none());
}

#[test]
fn a_cargo_config_include_or_unknown_key_is_refused_for_every_root() {
    for (config, include) in [
        ("include = [\"../cfg/extra.toml\"]\n", true),
        ("Include = \"extra.toml\"\n", true),
        ("[[include]]\npath = \"extra.toml\"\n", true),
        ("[alias]\nb = \"build\"\n", false),
        ("[target.x.runner]\nk = 1\n", false),
    ] {
        let mut files = files();
        files
            .cargo_configs
            .insert(".cargo/config.toml".to_owned(), config.to_owned());
        let got = refusal(&files);
        if include {
            assert!(
                matches!(got, Some(ReleaseError::CargoConfigInclude { .. })),
                "{config}: {got:?}"
            );
        } else {
            assert!(
                matches!(got, Some(ReleaseError::CargoConfigKeyNotAllowed { .. })),
                "{config}: {got:?}"
            );
        }
    }
}

#[test]
fn the_refusal_of_an_unknown_cargo_key_names_the_file_and_the_key_path() {
    let mut files = files();
    files.cargo_configs.insert(
        ".cargo/config.toml".to_owned(),
        "[profile.release.package.dep]\nopt-level = 3\nrustflags = [\"x\"]\n".to_owned(),
    );
    let message = refusal(&files).map(|error| error.to_string());
    assert!(
        message
            .as_deref()
            .is_some_and(|text| text.contains(".cargo/config.toml")
                && text.contains("profile.release.package.dep.rustflags")),
        "{message:?}"
    );
}
