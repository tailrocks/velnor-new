// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cli_server::{Routes, Run, add_world, exists, start, text};
use super::world::{COMMIT, World, config, document, platforms};

const OWN: &str = "[package]\nname = \"app\"\ndescription = \"Own words.\"\nhomepage = \"https://own.test\"\nlicense = \"MIT\"\n";

fn inheriting(extra: &str) -> String {
    format!(
        "[package]\nname = \"app\"\n{extra}description.workspace = true\nlicense.workspace = true\nrepository.workspace = true\n"
    )
}

const ROOT: &str = "[workspace]\nmembers = [\"crates/app\"]\n\n[workspace.package]\ndescription = \"Shared words.\"\nlicense = \"Apache-2.0\"\nrepository = \"https://shared.test\"\n";

fn run_with(manifest: &str, files: &[(&str, &str)]) -> (Run, super::cli_server::Server) {
    let identity = format!(
        "name = \"app\"\nsource = \"acme/app\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\nmanifest = \"{manifest}\"\n"
    );
    let table = platforms("app");
    let mut world = World::new(config(&identity, &table), "v1.0.0", "1.0.0");
    for (path, text) in files {
        world.files.insert((*path).to_owned(), (*text).to_owned());
    }
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    let server = start(routes);
    (Run::new("workspace", &document(&identity, &table)), server)
}

fn targets(server: &super::cli_server::Server) -> Vec<String> {
    server
        .contents_requests()
        .into_iter()
        .map(|target| {
            target
                .trim_start_matches("/repos/acme/app/contents/")
                .trim_end_matches(&format!("?ref={COMMIT}"))
                .to_owned()
        })
        .collect()
}

fn update(run: &Run, server: &super::cli_server::Server) -> std::process::Output {
    run.go_to_candidate(server, &["--formula", "app", "--tag", "v1.0.0"])
}

#[test]
fn cli_an_explicit_workspace_path_is_resolved_from_the_directory_of_the_member() {
    let member = inheriting("workspace = \"../..\"\n");
    let (run, server) = run_with(
        "crates/app/Cargo.toml",
        &[("crates/app/Cargo.toml", &member), ("Cargo.toml", ROOT)],
    );
    let output = update(&run, &server);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(targets(&server), ["crates/app/Cargo.toml", "Cargo.toml"]);
    let formula = run.candidate_formula("app").unwrap_or_default();
    assert!(formula.contains("desc \"Shared words\"") && formula.contains("https://shared.test"));
}

#[test]
fn cli_a_workspace_path_above_the_repository_is_refused_without_a_workspace_request() {
    let member = inheriting("workspace = \"../../..\"\n");
    let (run, server) = run_with(
        "crates/app/Cargo.toml",
        &[("crates/app/Cargo.toml", &member), ("Cargo.toml", ROOT)],
    );
    let output = update(&run, &server);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert_eq!(targets(&server), ["crates/app/Cargo.toml"]);
    assert!(!exists(&run.candidate));
}

#[test]
fn cli_an_implicit_lookup_skips_a_package_only_manifest_and_finds_the_root() {
    let member = inheriting("");
    let (run, server) = run_with(
        "crates/app/Cargo.toml",
        &[
            ("crates/app/Cargo.toml", &member),
            ("crates/Cargo.toml", "[package]\nname = \"middle\"\n"),
            ("Cargo.toml", ROOT),
        ],
    );
    let output = update(&run, &server);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        targets(&server),
        ["crates/app/Cargo.toml", "crates/Cargo.toml", "Cargo.toml"]
    );
}

#[test]
fn cli_a_root_manifest_with_a_package_and_a_workspace_inherits_from_itself() {
    let root = format!("{}\n{ROOT}", inheriting(""));
    let (run, server) = run_with("Cargo.toml", &[("Cargo.toml", &root)]);
    let output = update(&run, &server);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(targets(&server), ["Cargo.toml"]);
}

#[test]
fn cli_a_member_that_inherits_nothing_needs_no_workspace_and_an_unreadable_one_fails() {
    let (run, server) = run_with("crates/app/Cargo.toml", &[("crates/app/Cargo.toml", OWN)]);
    let output = update(&run, &server);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(targets(&server), ["crates/app/Cargo.toml"]);
    let (run, server) = run_with(
        "crates/app/Cargo.toml",
        &[("crates/app/Cargo.toml", "[package"), ("Cargo.toml", ROOT)],
    );
    let output = update(&run, &server);
    assert_eq!(output.status.code(), Some(1));
    assert!(!exists(&run.candidate));
}
