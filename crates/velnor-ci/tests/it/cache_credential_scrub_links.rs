// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use crate::cache_credential_scrub_worktrees::{Home, SAVED, SECRET};

const CACHE: &str = ".cargo/registry/cache/index.example-1";
const DATABASE: &str = ".cargo/git/db/shared-1";
const INDEX: &str = ".cargo/registry/index/index.example-1";
const HEAD: &str = "ref: refs/heads/main\n";
const PLAIN: &str = "[core]\n\trepositoryformatversion = 0\n\tbare = true\n";
const OUTSIDE: &[&str] = &["HEAD", "config", "logs/HEAD", "hooks/post-fetch"];

fn plant_outside(home: &Home) {
    for name in OUTSIDE {
        let content = match *name {
            "HEAD" => HEAD.to_owned(),
            "config" => format!(
                "[remote \"origin\"]\n\turl = https://x-access-token:{SECRET}@github.com/acme/x\n"
            ),
            _ => "exit 0\n".to_owned(),
        };
        home.repo
            .write_unstaged(&format!("outside/main/{name}"), &content);
    }
}

fn intact(directory: &Path) -> bool {
    OUTSIDE.iter().all(|name| directory.join(name).is_file())
}

fn git_file_rows(token: &str) -> Vec<(&'static str, String, String)> {
    vec![
        (
            "cache",
            format!("{CACHE}/topic/.git"),
            "gitdir: ../main\n".into(),
        ),
        (
            "database",
            format!("{DATABASE}/topic/.git"),
            "gitdir: ../main\n".into(),
        ),
        (
            "index",
            format!("{INDEX}/topic/.git"),
            "gitdir: ../main\n".into(),
        ),
        (
            "outside",
            format!("{CACHE}/topic/.git"),
            "gitdir: {outside}\n".into(),
        ),
        (
            "no-space",
            format!("{CACHE}/topic/.git"),
            "gitdir:{outside}\n".into(),
        ),
        (
            "tab",
            format!("{CACHE}/topic/.git"),
            "gitdir:\t{outside}\n".into(),
        ),
        (
            "dangling",
            format!("{CACHE}/topic/.git"),
            "gitdir: ../missing\n".into(),
        ),
        (
            "garbage",
            format!("{CACHE}/topic/.git"),
            "not a link\n".into(),
        ),
        ("empty", format!("{CACHE}/topic/.git"), String::new()),
        (
            "token",
            format!("{CACHE}/topic/.git"),
            format!("gitdir: {token}"),
        ),
        (
            "upper-case",
            format!("{CACHE}/topic/.GIT"),
            "gitdir: ../main\n".into(),
        ),
        (
            "submodule",
            format!("{CACHE}/super/vendor/.git"),
            "gitdir: ../.git/modules/vendor\n".into(),
        ),
        (
            "gitdir-link",
            format!("{CACHE}/topic/gitdir"),
            "gitdir: ../main\n".into(),
        ),
    ]
}

fn commondir_rows(token: &str) -> Vec<(&'static str, String, String)> {
    vec![
        (
            "commondir",
            format!("{CACHE}/topic/commondir"),
            "../main\n".into(),
        ),
        (
            "commondir-bare",
            format!("{CACHE}/topic/commondir"),
            "main\n".into(),
        ),
        (
            "commondir-outside",
            format!("{DATABASE}/commondir"),
            "{outside}\n".into(),
        ),
        (
            "commondir-case",
            format!("{CACHE}/topic/CommonDir"),
            "../main\n".into(),
        ),
        (
            "commondir-in-refs-admin",
            format!("{DATABASE}/refs/heads/x/commondir"),
            "../main\n".into(),
        ),
        (
            "commondir-token",
            format!("{DATABASE}/commondir"),
            token.to_owned(),
        ),
        (
            "commondir-standalone",
            format!("{CACHE}/standalone/commondir"),
            "../main\n".into(),
        ),
        (
            "commondir-index-case",
            format!("{INDEX}/.cache/co/mm/CommonDir"),
            "../main\n".into(),
        ),
        (
            "commondir-index-with-head",
            format!("{INDEX}/.cache/co/mm/commondir"),
            "../main\n".into(),
        ),
        (
            "commondir-index-head-case",
            format!("{INDEX}/.cache/co/mm/commondir"),
            "../main\n".into(),
        ),
    ]
}

fn link_rows(token: &str) -> Vec<(&'static str, String, String)> {
    let mut rows = git_file_rows(token);
    rows.extend(commondir_rows(token));
    rows
}

#[test]
fn a_git_link_or_commondir_file_anywhere_in_the_saved_paths_stops_the_sources_save() {
    let token = format!("https://x-access-token:{SECRET}@github.com/acme/x\n");
    let mut wrong = Vec::new();
    for (label, link, content) in link_rows(&token) {
        let home = Home::new(&format!("links-{label}"));
        plant_outside(&home);
        let outside = home.repo.root().join("outside/main");
        home.repo
            .write_unstaged(&format!("home/{CACHE}/main/HEAD"), HEAD);
        home.repo.write_unstaged(
            &format!("home/{CACHE}/super/.git/modules/vendor/HEAD"),
            HEAD,
        );
        home.repo
            .write_unstaged(&format!("home/{CACHE}/topic/HEAD"), HEAD);
        home.repo
            .write_unstaged(&format!("home/{DATABASE}/HEAD"), HEAD);
        home.repo
            .write_unstaged(&format!("home/{DATABASE}/config"), PLAIN);
        home.repo
            .write_unstaged(&format!("home/{DATABASE}/topic/HEAD"), HEAD);
        home.repo
            .write_unstaged(&format!("home/{DATABASE}/refs/heads/x/HEAD"), HEAD);
        if label == "commondir-index-with-head" {
            home.repo
                .write_unstaged(&format!("home/{INDEX}/.cache/co/mm/HEAD"), HEAD);
        } else if label == "commondir-index-head-case" {
            home.repo
                .write_unstaged(&format!("home/{INDEX}/.cache/co/mm/Head"), HEAD);
        }
        let content = content.replace("{outside}", &outside.display().to_string());
        home.repo.write_unstaged(&format!("home/{link}"), &content);
        if !home.refused_as_git_link(label) || !intact(&outside) || !home.at(&link).is_file() {
            wrong.push(label);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

#[test]
fn a_git_directory_and_an_index_entry_named_commondir_are_still_saved() {
    let entry =
        "\u{3}\u{2}\x00\x00\x00etag\x001.0.0\x00{\"name\":\"commondir\",\"vers\":\"1.0.0\"}\x00";
    let mut wrong = Vec::new();
    for (label, files) in [
        (
            "index-git-directory",
            vec![
                (format!("{INDEX}/.git/HEAD"), HEAD),
                (format!("{INDEX}/.git/config"), PLAIN),
                (format!("{INDEX}/.git/objects/pack/pack-1.pack"), "pack"),
            ],
        ),
        (
            "index-entry",
            vec![(format!("{INDEX}/.cache/co/mm/commondir"), entry)],
        ),
    ] {
        let home = Home::new(&format!("links-kept-{label}"));
        for (path, content) in &files {
            home.repo.write_unstaged(&format!("home/{path}"), content);
        }
        let (written, _) = home.decide(label);
        let kept = files.iter().all(|(path, _)| home.at(path).is_file());
        if written != SAVED || !kept {
            wrong.push(label);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

#[test]
fn a_ref_named_like_a_git_link_is_saved() {
    let mut wrong = Vec::new();
    for name in ["commondir", "gitdir"] {
        let home = Home::new(&format!("ref-{name}"));
        home.repo
            .write_unstaged(&format!("home/{DATABASE}/HEAD"), HEAD);
        home.repo
            .write_unstaged(&format!("home/{DATABASE}/config"), PLAIN);
        let reference = format!("{DATABASE}/refs/heads/x/{name}");
        home.repo.write_unstaged(
            &format!("home/{reference}"),
            &format!("{}\n", "a".repeat(40)),
        );
        let (written, _) = home.decide(name);
        if written != SAVED || !home.at(&reference).is_file() {
            wrong.push(name);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}
