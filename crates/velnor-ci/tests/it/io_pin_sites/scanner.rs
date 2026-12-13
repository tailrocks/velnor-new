// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use super::forms::{Site, text_sites};
use super::toml_forms::toml_sites;

pub(super) type Found = Vec<(usize, &'static str, String)>;

pub(super) fn found(sites: Vec<Site>) -> Found {
    let mut found: Found = sites
        .into_iter()
        .map(|site| (site.line, site.form, site.value))
        .collect();
    found.sort();
    found
}

pub(super) fn expect(rows: &[(usize, &'static str, &str)]) -> Found {
    let mut want: Found = rows
        .iter()
        .map(|(line, form, value)| (*line, *form, (*value).to_owned()))
        .collect();
    want.sort();
    want
}

#[test]
fn the_scanner_reads_every_pin_form_and_exempts_no_floating_toolchain() {
    let workflow = "\
env:
  RUSTUP_TOOLCHAIN: stable
  RUSTUP_TOOLCHAIN: '9.1.1'
  RUSTUP_TOOLCHAIN: 'stable'
run: rustup toolchain install 9.1.2 --profile minimal
run: 'mise exec ''rust[mr_boxington=true]@9.1.3'' ''mr-boxington[workflow=release.yml@refs/heads/main]@v9.2.1'' -- cargo'
run: mise exec rust@9.1.4 mr-boxington@9.2.2
VELNOR_MISE_CONFIG: 'tools = { \"rust\" = { version = \"9.1.5\" }, \"mr-boxington\" = { version = \"v9.2.3\", workflow = \"w\" } }'
VELNOR_MISE_LOCK: 'tools = { \"rust\" = [ { version = \"9.1.6\", specifiers = [\"9.1.7\"] } ], \"mr-boxington\" = [ { version = \"9.2.4\" } ] }'
VELNOR_MISE_CONFIG: 'tools = { \"rust\" = \"9.1.8\", \"mr-boxington\" = \"v9.2.5\" }'
FROM rust:9.1.9-slim-trixie@sha256:abc AS build
";
    assert_eq!(
        found(text_sites("a.yml", workflow)),
        expect(&[
            (2, "RUSTUP_TOOLCHAIN", "stable"),
            (3, "RUSTUP_TOOLCHAIN", "9.1.1"),
            (4, "RUSTUP_TOOLCHAIN", "stable"),
            (5, "rustup toolchain install", "9.1.2"),
            (6, "exec pin", "9.1.3"),
            (6, "exec pin", "9.2.1"),
            (7, "exec pin", "9.1.4"),
            (7, "exec pin", "9.2.2"),
            (8, "VELNOR_MISE version", "9.1.5"),
            (8, "VELNOR_MISE version", "9.2.3"),
            (9, "VELNOR_MISE version", "9.1.6"),
            (9, "VELNOR_MISE specifiers", "9.1.7"),
            (9, "VELNOR_MISE version", "9.2.4"),
            (10, "VELNOR_MISE version", "9.1.8"),
            (10, "VELNOR_MISE version", "9.2.5"),
            (11, "image tag", "9.1.9"),
        ])
    );
    assert_eq!(text_sites("a.sh", "RUSTUP_TOOLCHAIN=stable\n").len(), 1);
}

#[test]
fn the_scanner_reads_the_mbx_action_inputs_in_generated_workflows() {
    let workflow = "\
jobs:
  build:
    steps:
      - id: first
        uses: jdx/mr-boxington-action@abc
        with:
          backend: github
          toolchain: '9.1.1'
          version: '9.2.1'
        env:
          version: not-an-input
      - uses: jdx/mr-boxington-action@abc
        with:
          version: 'v9.2.2'
      - name: other action
        uses: other/action@abc
        with:
          toolchain: '9.9.9'
          version: '9.9.9'
";
    assert_eq!(
        found(text_sites("w.yml", workflow)),
        expect(&[
            (8, "mbx action toolchain", "9.1.1"),
            (9, "mbx action version", "9.2.1"),
            (14, "mbx action version", "9.2.2"),
            (18, "action toolchain input", "9.9.9"),
        ])
    );
}

#[test]
fn the_scanner_reads_the_mbx_action_inputs_in_workflows_toml() -> Result<(), Box<dyn Error>> {
    let config = "\
[[workflow]]
[[workflow.job]]
[[workflow.job.step]]
uses = \"mr-boxington\"
with = { version = \"9.2.1\", toolchain = \"9.1.1\", cache = \"true\" }
[[workflow.job.step]]
uses = \"other\"
with = { version = \"9.9.9\", toolchain = \"9.9.9\" }
";
    assert_eq!(
        found(toml_sites(".velnor/workflows.toml", config)?),
        expect(&[
            (0, "mbx action toolchain", "9.1.1"),
            (0, "mbx action version", "9.2.1"),
        ])
    );
    Ok(())
}

#[test]
fn the_scanner_reads_compiler_identity_literals_in_code_files_only() {
    let script = "\
[[ \"$rustc_release\" == 9.1.1 && \"$x\" ]]
[[ \"$rustc_version\" == 'rustc 9.1.2 '* ]] || fail
[[ \"$cargo_version\" == 'cargo 9.1.3 '* ]] || fail
if lines.get(\"release\") != \"9.1.4\": pass
printf 'release: 9.1.5\\n'
OFFICIAL_MBX_VERSION = \"9.2.1\"
the releases: 9.9.9 and rustc 9.9
";
    assert_eq!(
        found(text_sites("a.sh", script)),
        expect(&[
            (1, "compiler identity", "9.1.1"),
            (2, "compiler identity", "9.1.2"),
            (3, "compiler identity", "9.1.3"),
            (4, "compiler identity", "9.1.4"),
            (5, "compiler identity", "9.1.5"),
            (6, "mbx version constant", "9.2.1"),
        ])
    );
    assert_eq!(found(text_sites("a.md", script)), expect(&[]));
}

#[test]
fn the_scanner_reads_toml_pins() -> Result<(), Box<dyn Error>> {
    let lock = toml_sites(
        "x/mise.lock",
        "[[tools.rust]]\nversion = \"9.1.1\"\nspecifiers = [\"9.1.1\"]\n[[tools.mr-boxington]]\nversion = \"9.2.1\"\n",
    )?;
    assert_eq!(lock.len(), 3);
    let config = toml_sites(
        "x/mise.toml",
        "[tools]\nrust = { version = \"9.1.1\" }\n\"mr-boxington\" = \"v9.2.1\"\n",
    )?;
    assert_eq!(config.len(), 2);
    let channel = toml_sites("rust-toolchain.toml", "[toolchain]\nchannel = \"9.1.1\"\n")?;
    assert_eq!(channel.len(), 1);
    Ok(())
}

#[test]
fn the_scanner_reads_every_spelling_of_a_toolchain_choice() {
    let workflow = "\
env:
  RUSTUP_TOOLCHAIN = \"9.1.1\"
  RUSTUP_TOOLCHAIN: ${{ matrix.rust }}
run: rustup toolchain install --profile minimal stable
run: rustup toolchain install -c clippy 9.1.2 --no-self-update
run: rustup default stable
run: rustup update nightly
uses: dtolnay/rust-toolchain@stable
FROM rust:stable AS build
";
    assert_eq!(
        found(text_sites("a.yml", workflow)),
        expect(&[
            (2, "RUSTUP_TOOLCHAIN", "9.1.1"),
            (3, "RUSTUP_TOOLCHAIN", "${{ matrix.rust }}"),
            (4, "rustup toolchain install", "stable"),
            (5, "rustup toolchain install", "9.1.2"),
            (6, "rustup default", "stable"),
            (7, "rustup update", "nightly"),
            (8, "rust-toolchain action", "stable"),
            (9, "image tag", "stable"),
        ])
    );
}

#[test]
fn the_scanner_reads_release_urls_in_code_files_only() {
    let url =
        "\"url\": \"https://github.com/jdx/mr-boxington/releases/download/v9.2.3/mbx.tar.gz\"\n";
    assert_eq!(
        found(text_sites("a.py", url)),
        expect(&[(1, "mbx release url", "9.2.3")])
    );
    assert_eq!(found(text_sites("a.md", url)), expect(&[]));
}

#[test]
fn the_scanner_reads_the_keys_the_generator_accepts_and_plain_toolchain_files()
-> Result<(), Box<dyn Error>> {
    let config = toml_sites(
        "mise.toml",
        "[tools]\n\"core:rust\" = \"9.1.1\"\nmr-boxington = \"9.2.1\"\n",
    )?;
    assert_eq!(
        found(config),
        expect(&[
            (0, "mise.toml tool", "9.1.1"),
            (0, "mise.toml tool", "9.2.1")
        ])
    );
    let lock = toml_sites(
        "mise.lock",
        "[[tools.\"core:rust\"]]\nversion = \"9.1.3\"\n",
    )?;
    assert_eq!(found(lock), expect(&[(0, "mise.lock version", "9.1.3")]));
    let plain = toml_sites("rust-toolchain", "9.1.2\n")?;
    assert_eq!(found(plain), expect(&[(1, "rust-toolchain file", "9.1.2")]));
    Ok(())
}
