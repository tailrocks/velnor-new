// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_mbx::{MBX_LOCK, MBX_TOOL, MBX_WRAPPER, key_order, without_routing};
use crate::mise_repo::{REPO_MISE_CONFIG, REPO_MISE_LOCK};
use crate::mise_world::{World, assert_failed, job_fixture};

const HEAD: &str = "[settings]\nlockfile = true\n\n";
const NODE_LOCK: &str = "[[tools.node]]\nversion = \"26.13.1\"\nbackend = \"core:node\"\n";
const RUST_LOCK: &str = "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
const CORE_RUST_LOCK: &str =
    "[[tools.\"core:rust\"]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
const NATIVE_RUST: &str = "rust = { version = \"1.90.0\", mr_boxington = true }\n";
const CORE_RUST: &str = "\"core:rust\" = { version = \"1.90.0\", mr_boxington = true }\n";
const PLAIN_RUST: &str = "rust = \"1.90.0\"\n";
const ARRAY_RUST: &str = "rust = [{ version = \"1.90.0\", mr_boxington = true }]\n";

#[test]
fn mise_action_accepts_the_repository_mise_config() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace_with_lock(REPO_MISE_CONFIG, REPO_MISE_LOCK)?;
    world.plant_pinned_mbx()?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    let calls = world.calls();
    let received = String::from_utf8(calls[0].files["mise.toml"].clone())?;
    assert_eq!(
        received.parse::<toml::Table>()?,
        without_routing(REPO_MISE_CONFIG)?
    );
    assert_eq!(
        key_order(&received, "tools")?,
        key_order(REPO_MISE_CONFIG, "tools")?
    );
    assert_eq!(calls[0].files["mise.lock"], REPO_MISE_LOCK.as_bytes());
    Ok(())
}

#[test]
fn mise_action_refuses_a_wrapper_that_is_not_the_standard_cargo_shim() -> Result<()> {
    let rows = [
        (
            "[wrappers.rustc]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
            "wrappers.rustc",
        ),
        (
            "[wrappers.cargo]\ncommand = \"sccache\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
            "wrappers.cargo",
        ),
        (
            "[wrappers.cargo]\ncommand = \"mbx\"\nargs = [\"--evil\"]\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n",
            "wrappers.cargo",
        ),
        (
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\", RUSTC_WRAPPER = \"/tmp/evil\" }\n",
            "wrappers.cargo",
        ),
        (
            "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"0\" }\n",
            "wrappers.cargo",
        ),
        ("wrappers = \"mbx\"\n", "wrappers"),
    ];
    each_row(&rows, |(snippet, name)| {
        let world = World::new()?;
        world.install_mise()?;
        let config =
            format!("{snippet}\n[tools]\nnode = \"26.13.1\"\n\n[settings]\nlockfile = true\n");
        world.init_workspace_with(&config, true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!(
                "unsupported: mise policy: mise.toml key '{name}' is not supported by velnor-runner"
            ),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{name}");
        Ok(())
    })
}

#[test]
fn mise_action_refuses_mbx_routing_without_the_pinned_mbx_tool() -> Result<()> {
    let node = "node = \"26.13.1\"\n";
    let native = "rust = { version = \"1.90.0\", mr_boxington = true }\n";
    let rust_lock = "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
    let node_lock = "[[tools.node]]\nversion = \"26.13.1\"\nbackend = \"core:node\"\n";
    let evil = |backend: &str| {
        format!("[[tools.mr-boxington]]\nversion = \"1.31.0\"\nbackend = \"{backend}\"\n")
    };
    let missing = "MBX routing without tool 'mr-boxington' in mise.toml";
    let listed = "[packslip:github.com/jdx/mr-boxington, github:jdx/mr-boxington]";
    let github = format!(
        "backend 'github:evil/mr-boxington' of tool 'mr-boxington' that is not in its registry list {listed}"
    );
    let packslip = format!(
        "backend 'packslip:github.com/evil/mr-boxington' of tool 'mr-boxington' that is not in its registry list {listed}"
    );
    let unpinned = "backend 'github:jdx/mr-boxington' of tool 'mr-boxington' for MBX routing";
    let rows = [
        (
            "wrapper, no tool",
            format!("{node}{MBX_WRAPPER}"),
            node_lock.to_owned(),
            missing.to_owned(),
        ),
        (
            "option, no tool",
            native.to_owned(),
            rust_lock.to_owned(),
            missing.to_owned(),
        ),
        (
            "wrapper, github lock backend",
            format!("{node}{MBX_TOOL}{MBX_WRAPPER}"),
            format!("{node_lock}\n{}", evil("github:evil/mr-boxington")),
            github,
        ),
        (
            "wrapper, registry-listed github backend",
            format!("{node}{MBX_TOOL}{MBX_WRAPPER}"),
            format!("{node_lock}\n{}", evil("github:jdx/mr-boxington")),
            unpinned.to_owned(),
        ),
        (
            "option, packslip lock backend",
            format!("{native}{MBX_TOOL}"),
            format!(
                "{rust_lock}\n{}",
                evil("packslip:github.com/evil/mr-boxington")
            ),
            packslip,
        ),
    ];
    for (label, tools, lock, expected) in &rows {
        let world = World::new()?;
        world.install_mise()?;
        let config = format!("[settings]\nlockfile = true\n\n[tools]\n{tools}");
        world.init_workspace_with_lock(&config, lock)?;
        world.plant_pinned_mbx()?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!("unsupported: mise policy: {expected} is not supported by velnor-runner"),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
    }
    Ok(())
}

#[test]
fn mise_action_accepts_mr_boxington_true_on_the_rust_tools() -> Result<()> {
    let rows: [(&str, &str, bool); 5] = [
        ("rust", NATIVE_RUST, false),
        ("core:rust", CORE_RUST, false),
        ("wrapper only", PLAIN_RUST, true),
        ("both", NATIVE_RUST, true),
        ("array form", ARRAY_RUST, false),
    ];
    each_row(&rows, |(label, rust, wrapper)| {
        let world = World::new()?;
        world.install_mise()?;
        let wrappers = if wrapper { MBX_WRAPPER } else { "" };
        let input = format!("{HEAD}[tools]\n{rust}{MBX_TOOL}node = \"26.13.1\"\n{wrappers}");
        let rust_lock = if rust == CORE_RUST {
            CORE_RUST_LOCK
        } else {
            RUST_LOCK
        };
        let lock = format!("{rust_lock}\n{MBX_LOCK}\n{NODE_LOCK}");
        world.init_workspace_with_lock(&input, &lock)?;
        world.plant_pinned_mbx()?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert!(ran.has_line("job succeeded"), "{label}: {}", ran.stdout);
        let calls = world.calls();
        let received = String::from_utf8(calls[0].files["mise.toml"].clone())?;
        assert_eq!(
            received.parse::<toml::Table>()?,
            without_routing(&input)?,
            "{label}"
        );
        assert_eq!(
            key_order(&received, "tools")?,
            key_order(&input, "tools")?,
            "{label}"
        );
        assert_eq!(calls[0].files["mise.lock"], lock.as_bytes(), "{label}");
        Ok(())
    })
}
