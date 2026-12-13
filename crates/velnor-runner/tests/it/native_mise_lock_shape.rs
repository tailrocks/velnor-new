// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_world::{World, job_fixture};
use crate::native_mise_lock_urls::{
    API, Case, DOWNLOAD, JACTIONLINT, LINUX, case, locked, outside, refuse_all,
};
use crate::native_mise_values::{HEAD, refused};

#[test]
fn mise_action_refuses_a_url_key_that_is_not_a_plain_string_or_is_not_lower_case() -> Result<()> {
    let jl = "jactionlint";
    let good = format!("{DOWNLOAD}v1/x.tgz");
    let with_this_value = |name: &str| format!("lock {name} of tool 'jactionlint' with this value");
    let rows: Vec<Case> = vec![
        case(
            "array url",
            jl,
            JACTIONLINT,
            &format!("url = [\"{good}\"]"),
            with_this_value("url"),
        ),
        case(
            "table url",
            jl,
            JACTIONLINT,
            &format!("url = {{ inner = \"{good}\" }}"),
            with_this_value("url"),
        ),
        case(
            "array url_api",
            jl,
            JACTIONLINT,
            &format!("url_api = [\"{API}7\"]"),
            with_this_value("url_api"),
        ),
        case(
            "upper case URL",
            jl,
            JACTIONLINT,
            &format!("URL = \"{good}\""),
            outside("URL", &good, jl, ""),
        ),
        case(
            "mixed case Url_Api",
            jl,
            JACTIONLINT,
            &format!("Url_Api = \"{API}7\""),
            outside("Url_Api", &format!("{API}7"), jl, ""),
        ),
        case(
            "upper case URL that is an array",
            jl,
            JACTIONLINT,
            &format!("URL = [\"{good}\"]"),
            with_this_value("URL"),
        ),
    ];
    refuse_all(&rows)
}

#[test]
fn mise_action_refuses_a_lock_field_outside_the_shape_of_the_repository_lock() -> Result<()> {
    let jl = "jactionlint";
    let entry = |before: &str| {
        format!("{before}[[tools.\"{jl}\"]]\nversion = \"1\"\nbackend = \"{JACTIONLINT}\"\n")
    };
    let top = |tail: &str| format!("{}{tail}", locked(jl, JACTIONLINT, LINUX, ""));
    let rows: Vec<Case> = vec![
        (
            "top-level table",
            top("\n[conda-packages]\nx = \"1\"\n"),
            "lock top-level key 'conda-packages'".into(),
        ),
        (
            "top-level array of tables",
            top("\n[[hooks]]\nrun = \"true\"\n"),
            "lock top-level key 'hooks'".into(),
        ),
        (
            "top-level scalar",
            entry("extra = 1\n"),
            "lock top-level key 'extra'".into(),
        ),
        (
            "lockfile_version that is a table",
            entry("[lockfile_version]\nx = 1\n"),
            "lock top-level key 'lockfile_version'".into(),
        ),
        (
            "entry field",
            format!("{}hook = \"x\"\n", entry("")),
            format!("lock field 'hook' of tool '{jl}'"),
        ),
        (
            "entry table",
            format!("{}[tools.\"{jl}\".env]\nX = \"1\"\n", entry("")),
            format!("lock field 'env' of tool '{jl}'"),
        ),
        (
            "option field",
            format!("{}[tools.\"{jl}\".options]\nexec = \"x\"\n", entry("")),
            format!("lock option 'exec' of tool '{jl}'"),
        ),
        (
            "platform field",
            locked(jl, JACTIONLINT, LINUX, "post_install = \"x\""),
            format!("lock platform field 'post_install' of tool '{jl}'"),
        ),
        (
            "platform field that is a table",
            locked(jl, JACTIONLINT, LINUX, "env = { X = \"1\" }"),
            format!("lock platform field 'env' of tool '{jl}'"),
        ),
        (
            "platform key that is not a table",
            format!("{}\"platforms.linux-x64\" = \"x\"\n", entry("")),
            format!("lock field 'platforms.linux-x64' of tool '{jl}'"),
        ),
    ];
    each_row(
        &rows.iter().collect::<Vec<_>>(),
        |(label, lock, expected)| refused(label, "", lock, expected),
    )
}

#[test]
fn mise_action_accepts_every_field_of_the_repository_lock_shape() -> Result<()> {
    let fields = format!(
        "checksum_source = \"mise-versions\"\nprovenance = \"github-attestations\"\nsigner = \"s\"\nrepository_ids = \"1\"\nurl = \"{DOWNLOAD}v2.6.0/j.tgz\"\nurl_api = \"{API}7\""
    );
    let lock = format!(
        "lockfile_version = 3\n\n[[tools.jactionlint]]\nversion = \"2.6.0\"\nbackend = \"{JACTIONLINT}\"\nspecifiers = [\"2.6.0\"]\nunsupported_platforms = [\"windows-x64\"]\n\n[tools.jactionlint.options]\ncomponents = \"x\"\nprofile = \"minimal\"\ntargets = \"y\"\n\n[tools.jactionlint.{LINUX}]\nchecksum = \"sha256:00\"\n{fields}\n"
    );
    let world = World::new()?;
    world.install_mise()?;
    let tools = "[tools]\njactionlint = \"2.6.0\"\n";
    world.init_workspace_with_lock(&format!("{HEAD}{tools}"), &lock)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(())
}
