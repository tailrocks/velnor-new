// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_world::{World, job_fixture};
use crate::native_mise_values::{HEAD, NODE_LOCK, Row, refused};

#[test]
fn mise_action_refuses_template_syntax() -> Result<()> {
    let values = [
        ("exec", "[env]\nX = '{{ exec(command=\"id\") }}'\n"),
        ("statement", "[env]\nX = \"{% if true %}x{% endif %}\"\n"),
        ("comment", "[env]\nX = \"{# c #}\"\n"),
        ("array of tables", "[[env]]\nX = \"{{ x }}\"\n"),
        ("value table", "[env]\nX = { value = \"{{ x }}\" }\n"),
    ];
    each_row(&values, |(label, body)| {
        refused(label, body, "", "[env] value of 'X' with template syntax")
    })?;
    let rows: [Row; 8] = [
        (
            "env key",
            "[env]\n\"{{ x }}\" = \"1\"\n",
            "",
            "[env] name '{{ x }}' with template syntax",
        ),
        (
            "vars",
            "[vars]\nV = \"{{ x }}\"\n",
            "",
            "[vars] value of 'V' with template syntax",
        ),
        (
            "string version",
            "[tools]\nnode = \"{{ x }}\"\n",
            NODE_LOCK,
            "tool option 'version' of 'node' with template syntax",
        ),
        (
            "table version",
            "[tools]\nnode = { version = \"{{ x }}\" }\n",
            NODE_LOCK,
            "tool option 'version' of 'node' with template syntax",
        ),
        (
            "workflow",
            "[tools]\nnode = { version = \"26.13.1\", workflow = \"{{ x }}\" }\n",
            NODE_LOCK,
            "tool option 'workflow' of 'node' with template syntax",
        ),
        (
            "os array",
            "[tools]\nnode = { version = \"26.13.1\", os = [\"{{ x }}\"] }\n",
            NODE_LOCK,
            "tool option 'os' of 'node' with template syntax",
        ),
        (
            "tool key",
            "[tools]\n\"{{ x }}\" = \"1\"\n",
            "",
            "tool '{{ x }}' with template syntax",
        ),
        (
            "settings",
            "idiomatic_version_file_enable_tools = [\"{{ x }}\"]\n",
            "",
            "[settings] key 'idiomatic_version_file_enable_tools' with template syntax",
        ),
    ];
    each_row(&rows, |row| refused(row.0, row.1, row.2, row.3))
}

fn locked(key: &str, backends: &[&str]) -> String {
    backends
        .iter()
        .map(|backend| {
            [
                "[[tools.\"",
                key,
                "\"]]\nversion = \"1\"\nbackend = \"",
                backend,
                "\"\n\n",
            ]
            .concat()
        })
        .collect()
}

#[test]
fn mise_action_refuses_a_lock_backend_that_differs_from_its_key() -> Result<()> {
    let rows: [(&str, &str, &[&str], &str); 6] = [
        (
            "bare key locked to another repository",
            "mr-boxington",
            &["github:example-attacker/mbx"],
            "backend 'github:example-attacker/mbx' of tool 'mr-boxington' that is not in its registry list [packslip:github.com/jdx/mr-boxington, github:jdx/mr-boxington]",
        ),
        (
            "core tool locked to another backend",
            "node",
            &["github:evil/node"],
            "backend 'github:evil/node' of tool 'node' that is not in its registry list [core:node]",
        ),
        (
            "prefixed key locked to another repository",
            "github:jdx/jactionlint",
            &["github:evil/x"],
            "backend 'github:evil/x' of tool 'github:jdx/jactionlint' that differs from its key",
        ),
        (
            "prefixed key locked to another prefix",
            "aqua:jdx/jactionlint",
            &["github:jdx/jactionlint"],
            "backend 'github' of tool 'aqua:jdx/jactionlint' that differs from its key",
        ),
        (
            "bare key with no registry row",
            "foo",
            &["core:node"],
            "tool 'foo' without a pinned registry entry",
        ),
        (
            "second entry that differs",
            "github:jdx/jactionlint",
            &["github:jdx/jactionlint", "github:evil/x"],
            "backend 'github:evil/x' of tool 'github:jdx/jactionlint' that differs from its key",
        ),
    ];
    each_row(&rows, |(label, key, backends, expected)| {
        refused(label, "", &locked(key, backends), expected)
    })?;
    let world = World::new()?;
    world.install_mise()?;
    let lock = format!(
        "{}{}{}",
        locked("github:jdx/arbitre", &["github:jdx/arbitre"]),
        locked("jactionlint", &["github:jdx/jactionlint"]),
        locked("mr-boxington", &["github:jdx/mr-boxington"])
    );
    let tools = "[tools]\n\"github:jdx/arbitre\" = \"v3.1.0\"\njactionlint = \"2.6.0\"\nmr-boxington = \"1.31.0\"\n";
    world.init_workspace_with_lock(&format!("{HEAD}{tools}"), &lock)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_runs(), 1);
    Ok(())
}
