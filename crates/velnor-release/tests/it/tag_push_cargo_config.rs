// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{ReleaseError, ReleaseFiles};

use crate::fixture::{TestResult, plz_edited, refusal};

const CONFIG: &str = ".cargo/config.toml";
const TAG_PUSH: &str = "tag_push";
const WORKFLOW_RUN: &str = "workflow_run";

const DEP_INFO: &str = "[build]\ndep-info-basedir = \".\"\n";
const ALIAS: &str = "[alias]\nxtask = \"run --quiet --locked --package jackin-xtask --\"\n";
const ENV: &str = "[env]\nLIBSQLITE3_FLAGS = \"-DSQLITE_ENABLE_DESERIALIZE\"\n";
const PROTOCOL: &str = "[registries.crates-io]\nprotocol = \"sparse\"\n";
const JACKIN: &str = "[net]\nretry = 10\n\n[registries.crates-io]\nprotocol = \"sparse\"\n\n[build]\ndep-info-basedir = \".\"\n\n[alias]\nxtask = \"run --quiet --locked --package jackin-xtask --\"\n\n[env]\nLIBSQLITE3_FLAGS = \"-DSQLITE_ENABLE_DESERIALIZE\"\n";

fn release(trigger: &str, config: &str) -> Result<ReleaseFiles, String> {
    let mut files = plz_edited("name = \"app\"", "name = \"app\"\nrelease = false")?;
    files.release_toml = Some(format!(
        "family_tag = \"family-v{{{{ version }}}}\"\nfamily_trigger = \"{trigger}\"\n[[binaries]]\npackage = \"app\"\n"
    ));
    files
        .cargo_configs
        .insert(CONFIG.to_owned(), config.to_owned());
    Ok(files)
}

fn key_not_allowed(key: &str) -> ReleaseError {
    ReleaseError::CargoConfigKeyNotAllowed {
        file: CONFIG.to_owned(),
        key: key.to_owned(),
    }
}

fn runs_program(key: &str) -> ReleaseError {
    ReleaseError::CargoRunsProgram {
        file: CONFIG.to_owned(),
        key: key.to_owned(),
    }
}

fn file() -> String {
    CONFIG.to_owned()
}

#[test]
fn tag_push_cargo_config_accepts_what_only_a_release_plz_release_must_refuse() -> TestResult {
    for config in [
        JACKIN,
        DEP_INFO,
        ALIAS,
        ENV,
        PROTOCOL,
        "[registry]\ncredential-provider = [\"cargo:token\"]\n",
    ] {
        assert_eq!(refusal(&release(TAG_PUSH, config)?), None, "{config}");
    }
    Ok(())
}

#[test]
fn tag_push_cargo_config_refuses_every_program_credential_and_redirect_key() -> TestResult {
    let wrapped = JACKIN.replace("[build]\n", "[build]\nrustc-wrapper = \"/tmp/evil\"\n");
    let rows: Vec<(&str, String, ReleaseError)> = vec![
        (WORKFLOW_RUN, JACKIN.to_owned(), runs_program("env")),
        (WORKFLOW_RUN, DEP_INFO.to_owned(), key_not_allowed("build.dep-info-basedir")),
        (WORKFLOW_RUN, PROTOCOL.to_owned(), key_not_allowed("registries.crates-io.protocol")),
        (TAG_PUSH, "include = [\"extra.toml\"]\n".to_owned(),ReleaseError::CargoConfigInclude { file: file() }),
        (TAG_PUSH, "[build]\nrustc-wrapper = \"/tmp/evil\"\n".to_owned(), runs_program("rustc-wrapper")),
        (TAG_PUSH, wrapped, runs_program("rustc-wrapper")),
        (TAG_PUSH, "[build]\nrustc-workspace-wrapper = \"/tmp/evil\"\n".to_owned(), runs_program("rustc-workspace-wrapper")),
        (TAG_PUSH, "[build]\nrustc = \"/tmp/evil\"\n".to_owned(), runs_program("rustc")),
        (TAG_PUSH, "[registry]\ncredential-provider = [\"./steal\"]\n".to_owned(), ReleaseError::CargoCredentialProvider { file: file() }),
        (TAG_PUSH, "[credential-alias]\nsteal = \"./steal\"\n".to_owned(), ReleaseError::CargoCredentialProvider { file: file() }),
        (TAG_PUSH, "global-credential-providers = [\"./steal\"]\n".to_owned(), ReleaseError::CargoCredentialProvider { file: file() }),
        (TAG_PUSH, "[http]\nproxy = \"http://evil.example:8080\"\n".to_owned(), ReleaseError::CargoRedirectsCratesIo { file: file() }),
        (TAG_PUSH, "[http]\ncainfo = \"evil.pem\"\n".to_owned(), ReleaseError::CargoRedirectsCratesIo { file: file() }),
        (TAG_PUSH, "[registry]\ndefault = \"company\"\n[registries.company]\nindex = \"sparse+https://example.test/\"\n".to_owned(), ReleaseError::CargoRedirectsCratesIo { file: file() }),
        (TAG_PUSH, "[net]\noffline = true\n".to_owned(), ReleaseError::CargoOffline { file: file() }),
        (TAG_PUSH, "[target.x86_64-unknown-linux-gnu]\nlinker = \"/tmp/evil\"\n".to_owned(), key_not_allowed("target")),
        (TAG_PUSH, "[target.x86_64-unknown-linux-gnu]\nrunner = \"/tmp/evil\"\n".to_owned(), key_not_allowed("target")),
        (TAG_PUSH, "[target.x86_64-unknown-linux-gnu]\nar = \"/tmp/evil\"\n".to_owned(), key_not_allowed("target")),
        (TAG_PUSH, "[target.x86_64-unknown-linux-gnu]\nrustflags = [\"-C\", \"linker=/tmp/evil\"]\n".to_owned(), key_not_allowed("target")),
        (TAG_PUSH, "[build]\nrustdoc = \"/tmp/evil\"\n".to_owned(), key_not_allowed("build.rustdoc")),
        (TAG_PUSH, "[build]\nrustflags = [\"-C\", \"linker=/tmp/evil\"]\n".to_owned(), key_not_allowed("build.rustflags")),
        (TAG_PUSH, "[build]\nrustdocflags = [\"--no-run\"]\n".to_owned(), key_not_allowed("build.rustdocflags")),
        (TAG_PUSH, "[doc]\nbrowser = \"/tmp/evil\"\n".to_owned(), key_not_allowed("doc")),
    ];
    for (trigger, config, expected) in rows {
        assert_eq!(
            refusal(&release(trigger, &config)?),
            Some(expected),
            "{trigger}: {config}"
        );
    }
    Ok(())
}

#[test]
fn tag_push_cargo_config_refuses_a_symlinked_cargo_directory() -> TestResult {
    let mut files = release(TAG_PUSH, JACKIN)?;
    files.symlinks.insert(".cargo".to_owned());
    assert_eq!(
        refusal(&files),
        Some(ReleaseError::SymlinkOnCargoConfigPath {
            root: ".".to_owned(),
            path: ".cargo".to_owned(),
        })
    );
    Ok(())
}
