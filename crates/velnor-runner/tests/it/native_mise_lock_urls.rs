// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_world::{World, job_fixture};
use crate::native_mise_values::{HEAD, refused};

pub(crate) const JACTIONLINT: &str = "github:jdx/jactionlint";
pub(crate) const DOWNLOAD: &str = "https://github.com/jdx/jactionlint/releases/download/";
pub(crate) const API: &str = "https://api.github.com/repos/jdx/jactionlint/releases/assets/";
const NODE_SOURCES: &str =
    "https://nodejs.org/dist/, https://unofficial-builds.nodejs.org/download/release/";
const BUN_DOWNLOAD: &str = "https://github.com/oven-sh/bun/releases/download/";
const BUN_API: &str = "https://api.github.com/repos/oven-sh/bun/releases/assets/";
pub(crate) const LINUX: &str = "\"platforms.linux-x64\"";

pub(crate) fn locked(key: &str, backend: &str, platform: &str, fields: &str) -> String {
    format!(
        "[[tools.\"{key}\"]]\nversion = \"1\"\nbackend = \"{backend}\"\n\n[tools.\"{key}\".{platform}]\nchecksum = \"sha256:00\"\n{fields}\n"
    )
}

pub(crate) fn outside(field: &str, url: &str, key: &str, allowed: &str) -> String {
    format!("lock {field} '{url}' of tool '{key}' outside [{allowed}]")
}

pub(crate) type Case = (&'static str, String, String);

pub(crate) fn case(
    label: &'static str,
    key: &str,
    backend: &str,
    fields: &str,
    expected: String,
) -> Case {
    (label, locked(key, backend, LINUX, fields), expected)
}

fn url(value: &str) -> String {
    format!("url = \"{value}\"")
}

pub(crate) fn refuse_all(rows: &[Case]) -> Result<()> {
    let rows: Vec<&Case> = rows.iter().collect();
    each_row(&rows, |(label, lock, expected)| {
        refused(label, "", lock, expected)
    })
}

#[test]
fn mise_action_refuses_a_lock_url_outside_the_release_source_of_its_backend() -> Result<()> {
    let evil = "https://github.com/evil/x/releases/download/v1/x.tgz";
    let climb = format!("{DOWNLOAD}../../../evil/x/releases/download/v1/x.tgz");
    let encoded = format!("{DOWNLOAD}%2e%2e/%2e%2e/%2e%2e/evil/x/releases/download/v1/x.tgz");
    let userinfo = "https://github.com@127.0.0.1/jdx/jactionlint/releases/download/v1/x.tgz";
    let loopback = "http://127.0.0.1:18765/evil.tar.gz";
    let api_evil = "https://api.github.com/repos/evil/x/releases/assets/1";
    let good = format!("{DOWNLOAD}v1/x.tgz");
    let jl = "jactionlint";
    let rows: Vec<Case> = vec![
        case(
            "loopback host",
            jl,
            JACTIONLINT,
            &url(loopback),
            outside("url", loopback, jl, DOWNLOAD),
        ),
        case(
            "another repository releases path",
            jl,
            JACTIONLINT,
            &url(evil),
            outside("url", evil, jl, DOWNLOAD),
        ),
        case(
            "dot segments",
            JACTIONLINT,
            JACTIONLINT,
            &url(&climb),
            outside("url", &climb, JACTIONLINT, DOWNLOAD),
        ),
        case(
            "encoded dot segments",
            JACTIONLINT,
            JACTIONLINT,
            &url(&encoded),
            outside("url", &encoded, JACTIONLINT, DOWNLOAD),
        ),
        case(
            "userinfo that hides the host",
            JACTIONLINT,
            JACTIONLINT,
            &url(userinfo),
            outside("url", userinfo, JACTIONLINT, DOWNLOAD),
        ),
        case(
            "url_api of another repository",
            jl,
            JACTIONLINT,
            &format!("{}\nurl_api = \"{api_evil}\"", url(&good)),
            outside("url_api", api_evil, jl, API),
        ),
        case(
            "url_api under the download path",
            jl,
            JACTIONLINT,
            &format!("url_api = \"{good}\""),
            outside("url_api", &good, jl, API),
        ),
    ];
    refuse_all(&rows)
}

#[test]
fn mise_action_refuses_a_lock_url_on_a_core_or_unsourced_backend() -> Result<()> {
    let loopback = "http://127.0.0.1:18765/evil.tar.gz";
    let node_host = "https://evil.example/dist/v26.13.1/node-v26.13.1-linux-x64.tar.gz";
    let api_evil = "https://api.github.com/repos/evil/x/releases/assets/1";
    let rows: Vec<Case> = vec![
        case(
            "core node on another host",
            "node",
            "core:node",
            &url(node_host),
            outside("url", node_host, "node", NODE_SOURCES),
        ),
        case(
            "core node with a url_api",
            "node",
            "core:node",
            &format!("url_api = \"{api_evil}\""),
            outside("url_api", api_evil, "node", ""),
        ),
        case(
            "core bun with another repository url_api",
            "bun",
            "core:bun",
            &format!("url_api = \"{api_evil}\""),
            outside("url_api", api_evil, "bun", BUN_API),
        ),
        case(
            "core tool without a source",
            "rust",
            "core:rust",
            &url(loopback),
            outside("url", loopback, "rust", ""),
        ),
    ];
    refuse_all(&rows)
}

fn shaped(
    label: &'static str,
    key: &str,
    backend: &str,
    field: &str,
    text: &str,
    allowed: &str,
) -> Case {
    case(
        label,
        key,
        backend,
        &format!("{field} = '{text}'"),
        outside(field, &text.escape_debug().to_string(), key, allowed),
    )
}

#[test]
fn mise_action_refuses_a_github_lock_url_that_is_not_an_exact_release_asset_path() -> Result<()> {
    let climb = format!(
        "{DOWNLOAD}v2.6.0/..;/..;/..;/..;/..;/nextest-rs/nextest/releases/download/v1/x.tgz"
    );
    let port = "https://github.com:443/jdx/jactionlint/releases/download/v1/x.tgz";
    let texts = [
        ("semicolon climb", climb),
        ("query", format!("{DOWNLOAD}v1/x.tgz?redirect=evil")),
        ("fragment", format!("{DOWNLOAD}v1/x.tgz#evil")),
        ("at sign", format!("{DOWNLOAD}v1/x@evil.tgz")),
        ("port", port.to_owned()),
        ("encoded slash", format!("{DOWNLOAD}v1%2Fx.tgz")),
        ("backslash", format!("{DOWNLOAD}v1\\x.tgz")),
        ("extra segment", format!("{DOWNLOAD}v1/a/x.tgz")),
        ("missing tag", format!("{DOWNLOAD}x.tgz")),
    ];
    let mut rows: Vec<Case> = texts
        .iter()
        .map(|(label, text)| shaped(label, "jactionlint", JACTIONLINT, "url", text, DOWNLOAD))
        .collect();
    for (label, text) in [
        ("api id with letters", format!("{API}7x")),
        ("api id with a path", format!("{API}7/8")),
    ] {
        rows.push(shaped(
            label,
            "jactionlint",
            JACTIONLINT,
            "url_api",
            &text,
            API,
        ));
    }
    refuse_all(&rows)
}

#[test]
fn mise_action_refuses_a_core_lock_url_that_is_not_an_exact_source_path() -> Result<()> {
    let texts = [
        (
            "core port",
            "https://nodejs.org:443/dist/v26.13.1/node.tar.gz",
        ),
        (
            "core query",
            "https://nodejs.org/dist/v26.13.1/node.tar.gz?x=1",
        ),
        (
            "core semicolon climb",
            "https://nodejs.org/dist/v26.13.1/..;/..;/evil.tar.gz",
        ),
    ];
    let rows: Vec<Case> = texts
        .iter()
        .map(|(label, text)| shaped(label, "node", "core:node", "url", text, NODE_SOURCES))
        .collect();
    refuse_all(&rows)
}

#[test]
fn mise_action_refuses_a_lock_url_in_an_unusual_place_or_shape() -> Result<()> {
    let loopback = "http://127.0.0.1:18765/evil.tar.gz";
    let jl = "jactionlint";
    let good = format!("{DOWNLOAD}v1/x.tgz");
    let mut second = locked(jl, JACTIONLINT, LINUX, &url(&good));
    second.push_str(&locked(jl, JACTIONLINT, LINUX, &url(loopback)));
    let nested = locked(jl, JACTIONLINT, "platforms.linux-x64", &url(loopback));
    let rows: Vec<Case> = vec![
        case(
            "another url key",
            jl,
            JACTIONLINT,
            &format!("url_mirror = \"{good}\""),
            outside("url_mirror", &good, jl, ""),
        ),
        case(
            "url that is not a string",
            jl,
            JACTIONLINT,
            "url = 1",
            "lock url of tool 'jactionlint' with this value".into(),
        ),
        (
            "second entry of the key",
            second,
            outside("url", loopback, jl, DOWNLOAD),
        ),
        (
            "nested platform table",
            nested,
            outside("url", loopback, jl, DOWNLOAD),
        ),
    ];
    refuse_all(&rows)
}

#[test]
fn mise_action_accepts_lock_urls_under_the_release_source_of_each_backend() -> Result<()> {
    let node = "https://nodejs.org/dist/v26.13.1/node-v26.13.1-linux-x64.tar.gz";
    let musl = "https://unofficial-builds.nodejs.org/download/release/v26.13.1/node-v26.13.1-linux-x64-musl.tar.gz";
    let bun = format!("{BUN_DOWNLOAD}bun-v1.5.0/bun-linux-x64.zip");
    let bun_api = format!("{BUN_API}900958804");
    let fields = format!("url = \"{DOWNLOAD}v2.6.0/j.tgz\"\nurl_api = \"{API}7\"");
    let bun_fields = format!("url = \"{bun}\"\nurl_api = \"{bun_api}\"");
    let lock = [
        locked("jactionlint", JACTIONLINT, LINUX, &fields),
        locked("bun", "core:bun", LINUX, &bun_fields),
        locked("node", "core:node", LINUX, &format!("url = \"{node}\"")),
        locked("node", "core:node", LINUX, &format!("url = \"{musl}\"")),
    ]
    .concat();
    let world = World::new()?;
    world.install_mise()?;
    let tools = "[tools]\njactionlint = \"2.6.0\"\nbun = \"1.5.0\"\nnode = \"26.13.1\"\n";
    world.init_workspace_with_lock(&format!("{HEAD}{tools}"), &lock)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_runs(), 1);
    Ok(())
}
