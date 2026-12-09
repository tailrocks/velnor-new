// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_mbx::{MBX_LOCK, MBX_TOOL, MBX_WRAPPER, key_order, without_routing};
use crate::mise_world::{World, assert_failed, job_fixture};

pub(crate) const HEAD: &str = "[settings]\nlockfile = true\n\n";
const GO_LOCK: &str = "[[tools.go]]\nversion = \"1.22.0\"\nbackend = \"core:go\"\n";
pub(crate) const NODE_LOCK: &str =
    "[[tools.node]]\nversion = \"26.13.1\"\nbackend = \"core:node\"\n";
const RUST_LOCK: &str = "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
const NODE: &str = "[tools]\nnode = { version = \"26.13.1\", ";

const NATIVE_RUST: &str = "rust = { version = \"1.90.0\", mr_boxington = true }\n";
const CORE_RUST: &str = "\"core:rust\" = { version = \"1.90.0\", mr_boxington = true }\n";
const PLAIN_RUST: &str = "rust = \"1.90.0\"\n";
const ARRAY_RUST: &str = "rust = [{ version = \"1.90.0\", mr_boxington = true }]\n";
pub(crate) type Row = (&'static str, &'static str, &'static str, &'static str);

pub(crate) fn refused(label: &str, body: &str, lock: &str, expected: &str) -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace_with_lock(&format!("{HEAD}{body}"), lock)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        &format!("unsupported: mise policy: {expected} is not supported by velnor-runner"),
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
    Ok(())
}

#[test]
fn mise_action_refuses_tool_specs_that_name_a_local_or_remote_code_source() -> Result<()> {
    let rows: [Row; 11] = [
        (
            "path",
            "[tools]\ngo = \"path:/tmp/go\"\n",
            GO_LOCK,
            "tool 'go' source 'path:/tmp/go'",
        ),
        (
            "path in a table",
            "[tools]\ngo = { version = \"path:/tmp/go\" }\n",
            GO_LOCK,
            "tool 'go' source 'path:/tmp/go'",
        ),
        (
            "path in an array",
            "[tools]\ngo = [\"1.22.0\", \"path:/tmp/go\"]\n",
            GO_LOCK,
            "tool 'go' source 'path:/tmp/go'",
        ),
        (
            "file url",
            "[tools]\nnode = \"file:///tmp/node\"\n",
            NODE_LOCK,
            "tool 'node' source 'file:///tmp/node'",
        ),
        (
            "file url in an option",
            "[tools]\n\"packslip:github.com/jdx/mr-boxington\" = { version = \"1\", workflow = \"file:///tmp/w\" }\n",
            "[[tools.\"packslip:github.com/jdx/mr-boxington\"]]\nversion = \"1\"\nbackend = \"packslip:github.com/jdx/mr-boxington\"\n",
            "tool 'packslip:github.com/jdx/mr-boxington' source 'file:///tmp/w'",
        ),
        (
            "vfox plugin url",
            "[tools]\n\"vfox:file:///tmp/p\" = \"1\"\n",
            "",
            "backend 'vfox' of tool 'vfox:file:///tmp/p'",
        ),
        (
            "asdf plugin",
            "[tools]\n\"asdf:evil\" = \"1\"\n",
            "",
            "backend 'asdf' of tool 'asdf:evil'",
        ),
        (
            "unknown plugin prefix",
            "[tools]\n\"plug:tool\" = \"1\"\n",
            "",
            "backend 'plug' of tool 'plug:tool'",
        ),
        (
            "registry name locked to vfox",
            "[tools]\nfoo = \"1\"\n",
            "[[tools.foo]]\nversion = \"1\"\nbackend = \"vfox:acme/foo\"\n",
            "backend 'vfox' of tool 'foo'",
        ),
        (
            "integer version",
            "[tools]\nnode = 22\n",
            NODE_LOCK,
            "tool 'node' with this value",
        ),
        (
            "registry name without a lock backend",
            "[tools]\nfoo = \"1\"\n",
            "[[tools.foo]]\nversion = \"1\"\n",
            "tool 'foo' without a backend in mise.lock",
        ),
    ];
    each_row(&rows, |row| refused(row.0, row.1, row.2, row.3))
}

#[test]
fn mise_action_refuses_tool_options_outside_the_safe_set() -> Result<()> {
    let rows: [Row; 7] = [
        (
            "postinstall",
            "postinstall = \"touch /tmp/x\" }\n",
            NODE_LOCK,
            "tool option 'postinstall' of 'node'",
        ),
        (
            "install_env",
            "install_env = \"A=1\" }\n",
            NODE_LOCK,
            "tool option 'install_env' of 'node'",
        ),
        (
            "depends",
            "depends = [\"go\"] }\n",
            NODE_LOCK,
            "tool option 'depends' of 'node'",
        ),
        (
            "url",
            "url = \"https://example.com/n.tgz\" }\n",
            NODE_LOCK,
            "tool option 'url' of 'node'",
        ),
        (
            "table value of a safe key",
            "os = { linux = \"x\" } }\n",
            NODE_LOCK,
            "tool option 'os' of 'node'",
        ),
        (
            "nested array of a safe key",
            "os = [[\"linux\"]] }\n",
            NODE_LOCK,
            "tool option 'os' of 'node'",
        ),
        (
            "mr_boxington",
            "mr_boxington = true }\n",
            NODE_LOCK,
            "tool option 'mr_boxington' of 'node'",
        ),
    ];
    each_row(&rows, |row| {
        refused(row.0, &format!("{NODE}{}", row.1), row.2, row.3)
    })?;
    for value in ["false", "\"true\"", "[true]"] {
        let rust = format!("[tools]\nrust = {{ version = \"1.90.0\", mr_boxington = {value} }}\n");
        refused(
            value,
            &rust,
            RUST_LOCK,
            "tool option 'mr_boxington' of 'rust'",
        )?;
    }
    let inline = "[tools]\n\"npm:foo[scripts=true]\" = \"1\"\n";
    refused(
        "inline options",
        inline,
        "",
        "tool 'npm:foo[scripts=true]' with inline options",
    )
}

#[test]
fn mise_action_refuses_every_package_and_ubi_backend() -> Result<()> {
    let backends = [
        "cargo", "go", "npm", "gem", "pipx", "pypi", "conda", "dotnet", "spm", "spinel", "ubi",
    ];
    each_row(&backends, |backend| {
        let key = format!("{backend}:pkg");
        let tools = format!("[tools]\n\"{key}\" = \"1.0.0\"\n");
        let lock = format!("[[tools.\"{key}\"]]\nversion = \"1.0.0\"\nbackend = \"{key}\"\n");
        let expected = format!("backend '{backend}' of tool '{key}'");
        refused(backend, &tools, &lock, &expected)?;
        refused(backend, &tools, "", &expected)
    })
}

#[test]
fn mise_action_refuses_a_ubi_tool_that_names_an_http_url() -> Result<()> {
    for key in [
        "ubi:http://example.com/tool.tgz",
        "ubi:https://example.com/tool.tgz",
    ] {
        let tools = format!("[tools]\n\"{key}\" = \"1\"\n");
        refused(key, &tools, "", &format!("backend 'ubi' of tool '{key}'"))?;
    }
    Ok(())
}

#[test]
fn mise_action_refuses_every_env_name_outside_the_allowlist() -> Result<()> {
    let names = [
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_KEY_0",
        "GIT_CONFIG_VALUE_0",
        "GIT_CONFIG_GLOBAL",
        "GIT_SSH_COMMAND",
        "HOST_CC",
        "TARGET_CC",
        "RANLIB",
        "PKG_CONFIG",
        "PKG_CONFIG_PATH",
        "CMAKE_C_COMPILER",
        "COMPILER_PATH",
        "GCC_EXEC_PREFIX",
        "GITHUB_ENV",
        "GITHUB_PATH",
        "GITHUB_OUTPUT",
        "RUNNER_TEMP",
        "GOTOOLCHAIN",
        "NODE_OPTIONS",
        "GREETING",
        "CARGO_HOME",
        "RUSTUP_HOME",
        "RUSTUP_TOOLCHAIN",
        "PATH",
        "Path",
        "HOME",
        "MISE_DATA_DIR",
        "BASH_ENV",
        "LD_PRELOAD",
        "CC",
        "RUSTFLAGS",
        "cflags",
        "bash_env",
    ];
    each_row(&names, |name| {
        let body = format!("[env]\n{name} = \"/x\"\n");
        refused("env", &body, "", &format!("[env] name '{name}'"))?;
        let rows = format!("[[env]]\n{name} = \"/x\"\n");
        refused("env", &rows, "", "[env] that is not a table")?;
        Ok(())
    })
}

#[test]
fn mise_action_refuses_env_names_that_are_not_identifiers() -> Result<()> {
    let names = [
        (r"BASH_ENV=/x\nFOO", r"BASH_ENV=/x\nFOO"),
        (r"X\nBASH_ENV", r"X\nBASH_ENV"),
        ("BASH_FUNC_cargo%%", "BASH_FUNC_cargo%%"),
        (r"A\rB", r"A\rB"),
        ("A B", "A B"),
        ("A-B", "A-B"),
        ("1A", "1A"),
        ("", ""),
    ];
    each_row(&names, |(key, shown)| {
        let body = format!("[env]\n\"{key}\" = \"/x\"\n");
        refused("env", &body, "", &format!("[env] name '{shown}'"))?;
        let rows = format!("[[env]]\n\"{key}\" = \"/x\"\n");
        refused("env", &rows, "", "[env] that is not a table")?;
        Ok(())
    })
}

#[test]
fn mise_action_accepts_table_options_inside_the_safe_set() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    let config =
        format!("{HEAD}[tools]\nnode = {{ version = \"26.13.1\", os = [\"linux\", \"macos\"] }}\n");
    world.init_workspace_with_lock(&config, NODE_LOCK)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_runs(), 1);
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
        world.plant_pinned_mbx()?;
        let wrappers = if wrapper { MBX_WRAPPER } else { "" };
        let input = format!("{HEAD}[tools]\n{rust}{MBX_TOOL}node = \"26.13.1\"\n{wrappers}");
        let lock = format!("{RUST_LOCK}\n{MBX_LOCK}\n{NODE_LOCK}");
        world.init_workspace_with_lock(&input, &lock)?;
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

#[test]
fn mise_action_refuses_a_lock_entry_without_a_backend_that_install_args_names() -> Result<()> {
    let rows: [(&str, &str, &str, &str); 4] = [
        (
            "prefixed key",
            "[[tools.\"npm:cowsay\"]]\nversion = \"1.6.0\"\n",
            "npm:cowsay",
            "backend 'npm' of tool 'npm:cowsay'",
        ),
        (
            "plain key",
            "[[tools.foo]]\nversion = \"1\"\n",
            "foo",
            "tool 'foo' without a backend in mise.lock",
        ),
        (
            "second entry",
            "[[tools.foo]]\nversion = \"1\"\nbackend = \"core:node\"\n\n[[tools.foo]]\nversion = \"2\"\n",
            "foo",
            "tool 'foo' without a backend in mise.lock",
        ),
        (
            "entry that is not a table",
            "[tools]\nfoo = \"1\"\n",
            "foo",
            "tool 'foo' without a backend in mise.lock",
        ),
    ];
    each_row(&rows, |(label, lock, words, expected)| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace_with_lock(HEAD, lock)?;
        let job = world.with_text(
            &job_fixture("mise_action_install_args"),
            &[("jactionlint shellcheck node", words)],
        )?;
        let ran = world.run(&job, &[])?;
        assert_failed(
            &ran,
            &format!("unsupported: mise policy: {expected} is not supported by velnor-runner"),
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
        Ok(())
    })
}

#[test]
fn mise_action_refuses_a_colon_keyed_tool_that_has_no_lock_entry() -> Result<()> {
    let other = "[[tools.node]]\nversion = \"1\"\nbackend = \"core:node\"\n";
    let rows = [
        ("aqua:nextest-rs/nextest/cargo-nextest", ""),
        ("github:tailrocks/alint", other),
        ("packslip:github.com/jdx/mr-boxington", other),
    ];
    each_row(&rows, |(key, lock)| {
        let body = format!("[tools]\n\"{key}\" = \"1\"\n");
        refused(
            key,
            &body,
            lock,
            &format!("tool '{key}' without a backend in mise.lock"),
        )
    })
}

#[test]
fn mise_action_refuses_a_top_level_env_that_is_not_a_table() -> Result<()> {
    let rows = [
        ("string array", "env = [\"A\", \"B\"]\n"),
        ("empty array", "env = []\n"),
        ("string", "env = \"A=1\"\n"),
        ("integer", "env = 1\n"),
        ("boolean", "env = true\n"),
        ("array of tables", "[[env]]\nA = \"1\"\n"),
        ("empty array of tables", "[[env]]\n"),
    ];
    each_row(&rows, |(label, body)| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace_with_lock(&format!("{body}\n{HEAD}"), "")?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            "unsupported: mise policy: [env] that is not a table is not supported by velnor-runner",
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
        Ok(())
    })
}
