// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use super::forms::text_sites;
use super::scanner::{expect, found};
use super::toml_forms::toml_sites;

#[test]
fn every_toolchain_a_rustup_command_selects_is_read() {
    let script = "\
rustup toolchain install 9.1.1 stable --profile minimal
rustup install 9.1.2
rustup override set 9.1.3
rustup run 9.1.4 cargo build
rustup update
rustup toolchain install 9.1.5 && rustup default 9.1.6 stable
rustup target add x86_64-unknown-linux-gnu
";
    assert_eq!(
        found(text_sites("a.sh", script)),
        expect(&[
            (1, "rustup toolchain install", "9.1.1"),
            (1, "rustup toolchain install", "stable"),
            (2, "rustup toolchain install", "9.1.2"),
            (3, "rustup override", "9.1.3"),
            (4, "rustup run", "9.1.4"),
            (5, "rustup update", "<none>"),
            (6, "rustup toolchain install", "9.1.5"),
            (6, "rustup default", "9.1.6"),
        ])
    );
}

#[test]
fn a_toolchain_given_by_a_flag_or_a_plus_argument_is_read() {
    let script = "\
curl https://sh.rustup.rs | sh -s -- -y --default-toolchain 9.1.7
sh rustup-init.sh --default-toolchain=9.1.8 -y
sh rustup-init.sh --default-toolchain none
rustup component add clippy --toolchain 9.1.9
cargo +nightly fmt
cargo +${{ matrix.rust }} test
cargo-nextest +x run
";
    assert_eq!(
        found(text_sites("a.sh", script)),
        expect(&[
            (1, "default toolchain flag", "9.1.7"),
            (2, "default toolchain flag", "9.1.8"),
            (4, "rustup toolchain flag", "9.1.9"),
            (5, "cargo toolchain", "nightly"),
            (6, "cargo toolchain", "${{ matrix.rust }}"),
        ])
    );
}

#[test]
fn a_toolchain_env_value_on_the_next_line_or_in_a_block_is_read() {
    let workflow = "\
env:
  A: 1
  RUSTUP_TOOLCHAIN: |
    9.1.1
  B:
  RUSTUP_TOOLCHAIN:
  C: x
  RUSTUP_TOOLCHAIN: >-
    ${{ matrix.rust }}
  RUSTUP_TOOLCHAIN: v9.1.2
";
    assert_eq!(
        found(text_sites("a.yml", workflow)),
        expect(&[
            (3, "RUSTUP_TOOLCHAIN", "9.1.1"),
            (6, "RUSTUP_TOOLCHAIN", "<unreadable>"),
            (8, "RUSTUP_TOOLCHAIN", "${{ matrix.rust }}"),
            (10, "RUSTUP_TOOLCHAIN", "v9.1.2"),
        ])
    );
    let script = "os.environ[\"RUSTUP_TOOLCHAIN\"] = \"9.1.3\"\n";
    assert_eq!(
        found(text_sites("a.py", script)),
        expect(&[(1, "RUSTUP_TOOLCHAIN", "9.1.3")])
    );
}

#[test]
fn an_exec_pin_that_is_not_a_version_is_read_in_code_files_only() {
    let workflow = "\
run: mise exec rust@${{ matrix.rust }} -- cargo test
run: mise exec rust@lts mr-boxington@$VERSION -- true
run: mise exec rust@v9.1.1 -- true
";
    assert_eq!(
        found(text_sites("a.yml", workflow)),
        expect(&[
            (1, "exec pin", "${{ matrix.rust }}"),
            (2, "exec pin", "lts"),
            (2, "exec pin", "$VERSION"),
            (3, "exec pin", "v9.1.1"),
        ])
    );
    assert_eq!(
        found(text_sites(
            "a.md",
            "run: mise exec rust@lts rust@${{ x }}\n"
        )),
        expect(&[])
    );
}

#[test]
fn an_image_tag_is_resolved_through_its_arg_or_fails() {
    let dockerfile = "\
ARG RUST_VERSION=9.1.1
FROM rust:${RUST_VERSION}-slim AS build
FROM rust:$MISSING AS other
FROM rust:slim
";
    assert_eq!(
        found(text_sites("Dockerfile", dockerfile)),
        expect(&[
            (2, "image tag", "9.1.1"),
            (3, "image tag", "$MISSING"),
            (4, "image tag", "slim"),
        ])
    );
}

#[test]
fn an_inline_mise_config_is_read_under_every_key_the_generator_accepts() {
    let workflow = "VELNOR_MISE_CONFIG: 'tools = { \"core:rust\" = \"9.1.1\", \"mr-boxington\" = \"9.2.1\" }'\n";
    assert_eq!(
        found(text_sites("a.yml", workflow)),
        expect(&[
            (1, "VELNOR_MISE version", "9.1.1"),
            (1, "VELNOR_MISE version", "9.2.1"),
        ])
    );
}

#[test]
fn the_release_url_of_a_lock_file_is_read() {
    let lock =
        "url = \"https://github.com/jdx/mr-boxington/releases/download/v9.2.1/mbx.tar.gz\"\n";
    assert_eq!(
        found(text_sites("mise.lock", lock)),
        expect(&[(1, "mbx release url", "9.2.1")])
    );
    assert_eq!(found(text_sites("a.md", lock)), expect(&[]));
}

#[test]
fn every_file_mise_reads_for_a_tool_version_is_read() -> Result<(), Box<dyn Error>> {
    let ci = toml_sites("mise.ci.toml", "[tools]\nrust = \"9.1.1\"\n")?;
    assert_eq!(found(ci), expect(&[(0, "mise.toml tool", "9.1.1")]));
    let config = toml_sites(
        ".config/mise/config.toml",
        "[tools]\n\"core:rust\" = \"9.1.2\"\n",
    )?;
    assert_eq!(found(config), expect(&[(0, "mise.toml tool", "9.1.2")]));
    let other = toml_sites("other/config.toml", "[tools]\nrust = \"9.1.3\"\n")?;
    assert_eq!(found(other), expect(&[]));
    let versions = toml_sites(
        ".tool-versions",
        "rust 9.1.4\nmr-boxington 9.2.1 v9.2.2 # note\nnodejs 20\n",
    )?;
    assert_eq!(
        found(versions),
        expect(&[
            (1, "tool-versions entry", "9.1.4"),
            (2, "tool-versions entry", "9.2.1"),
            (2, "tool-versions entry", "9.2.2"),
        ])
    );
    Ok(())
}
