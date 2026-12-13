// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use super::locate_pinned;

const STORE: &str = "/runner/tools/data";
const WHERE: &str = "/runner/tools/data/installs/mr-boxington/1.31.0";
const WHICH: &str = "/runner/tools/data/installs/mr-boxington/1.31.0/.mise-bins/mbx";
const REAL: &str = "/runner/tools/data/installs/mr-boxington/1.31.0/mbx";

fn canonical(links: &[(&str, &str)]) -> impl Fn(&Path) -> io::Result<PathBuf> {
    let links: HashMap<PathBuf, PathBuf> = [(STORE, STORE), (WHERE, WHERE), (WHICH, REAL)]
        .into_iter()
        .chain(links.iter().copied())
        .map(|(from, to)| (PathBuf::from(from), PathBuf::from(to)))
        .collect();
    move |path| {
        links
            .get(path)
            .cloned()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }
}

fn locate(where_out: &str, which_out: &str, links: &[(&str, &str)]) -> Result<PathBuf, String> {
    locate_pinned(where_out, which_out, &[Path::new(STORE)], canonical(links))
        .map_err(|error| error.to_string())
}

#[test]
fn accepts_what_real_mise_prints_and_returns_the_canonical_file() {
    let located = locate(&format!("{WHERE}\n"), &format!("{WHICH}\n"), &[]);
    assert_eq!(located, Ok(PathBuf::from(REAL)));
}

#[test]
fn refuses_a_candidate_that_resolves_outside_the_tool_root() {
    let sibling = "/runner/tools/data/installs/mbxhost/1.0.0/mbx";
    let dotdot = "/runner/tools/data/installs/mr-boxington/1.31.0/../../mbxhost/1.0.0/mbx";
    let rows = [
        (
            "symlink out of the store",
            WHICH,
            vec![(WHICH, "/tmp/evil/mbx")],
        ),
        ("symlink to a sibling tool", WHICH, vec![(WHICH, sibling)]),
        (
            "a path outside the store",
            "/tmp/evil",
            vec![("/tmp/evil", "/tmp/evil")],
        ),
        ("a sibling tool", sibling, vec![(sibling, sibling)]),
        ("dot-dot", dotdot, vec![(dotdot, sibling)]),
    ];
    for (name, which, links) in rows {
        let error = locate(WHERE, which, &links).expect_err(name);
        assert!(
            error.contains(&format!(
                "is not provided by tool 'mr-boxington' under {WHERE}"
            )),
            "{name}: {error}"
        );
    }
}

#[test]
fn refuses_a_tool_root_outside_the_store() {
    let links = [
        ("/tmp/evil", "/tmp/evil"),
        ("/tmp/evil/.mise-bins/mbx", "/tmp/evil/mbx"),
    ];
    let error = locate("/tmp/evil", "/tmp/evil/.mise-bins/mbx", &links).expect_err("outside");
    assert!(
        error.contains("outside the read-only tools store"),
        "{error}"
    );
}

#[test]
fn refuses_a_tool_root_that_links_out_of_the_store() {
    let error = locate(WHERE, WHICH, &[(WHERE, "/tmp/evil")]).expect_err("linked root");
    assert!(
        error.contains("resolves to /tmp/evil outside the read-only tools store"),
        "{error}"
    );
}

#[test]
fn names_the_provider_when_mise_prints_no_usable_root() {
    for where_out in ["", "relative/root", "\n"] {
        let error = locate(where_out, WHICH, &[]).expect_err(where_out);
        assert!(
            error.starts_with("mise policy: tool 'mr-boxington' is not installed"),
            "{where_out:?}: {error}"
        );
    }
    let missing = locate("/runner/tools/data/installs/mr-boxington/9.9.9", WHICH, &[]);
    assert!(
        missing
            .expect_err("missing root")
            .contains("is not installed")
    );
}

#[test]
fn refuses_a_relative_candidate_before_resolving_it() {
    let error = locate(WHERE, "bin/mbx", &[("bin/mbx", REAL)]).expect_err("relative");
    assert!(error.contains("not an absolute path"), "{error}");
}

#[test]
fn names_the_provider_when_mise_cannot_resolve_the_command() {
    let error = locate(WHERE, "\n", &[]).expect_err("no which");
    assert!(error.ends_with("(mise cannot resolve mbx)"), "{error}");
}
