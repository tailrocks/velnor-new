// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use super::cli_server::{
    Routes, Run, add_raw, add_recorded_taskrock_files, add_world, exists, release_json, start, text,
};
use super::world::{TASKROCK_IDENTITY, World, config, document, platforms};

const LISTING: &str = "/repos/tailrocks/taskrock/releases?per_page=100&page=";

fn paged(last_has_next: bool) -> (Routes, World) {
    let world = World::taskrock();
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    add_recorded_taskrock_files(&mut routes);
    let unrelated = serde_json::json!([{
        "tag_name": "rust-ci-v0.1.82", "name": "x", "draft": false, "prerelease": false, "assets": []
    }])
    .to_string();
    for page in 1..30 {
        add_raw(&mut routes, &format!("{LISTING}{page}"), &unrelated, true);
    }
    let real = serde_json::Value::Array(vec![release_json(&world)]).to_string();
    add_raw(&mut routes, &format!("{LISTING}30"), &real, last_has_next);
    (routes, world)
}

#[test]
fn cli_a_listing_that_ends_on_page_thirty_is_read_to_its_end() {
    let (routes, world) = paged(false);
    let server = start(routes);
    let run = Run::new(
        "page-thirty",
        &document(TASKROCK_IDENTITY, &platforms("taskrock")),
    );
    let output = run.go_to_candidate(&server, &[]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|t| t.starts_with(LISTING))
            .count(),
        30
    );
    assert!(
        server
            .requests()
            .iter()
            .all(|t| !t.contains("/releases/latest"))
    );
}

#[test]
fn cli_a_listing_that_still_has_a_next_page_after_page_thirty_fails_and_writes_nothing() {
    let (routes, _) = paged(true);
    let server = start(routes);
    let run = Run::new(
        "page-thirty-one",
        &document(TASKROCK_IDENTITY, &platforms("taskrock")),
    );
    let output = run.go_to_candidate(&server, &[]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(!exists(&run.candidate));
    assert!(server.requests().iter().all(|t| !t.ends_with("page=31")));
}

fn formula(name: &str, owner: &str) -> (String, String) {
    (
        format!(
            "name = \"{name}\"\nsource = \"{owner}/{name}\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\n"
        ),
        platforms(name),
    )
}

#[test]
fn cli_one_failing_formula_does_not_hold_back_a_valid_one_but_fails_the_run() {
    let mut routes = Routes::new();
    let mut text_of = String::from("schema = 1\nbot_app = \"acme-tap-bot\"\n");
    let mut worlds = Vec::new();
    for name in ["alpha", "beta", "gamma"] {
        let (identity, table) = formula(name, "acme");
        let _ = write!(
            text_of,
            "\n[[formula]]\n{identity}\n[formula.platforms]\n{table}"
        );
        let mut world = World::new(config(&identity, &table), "v1.0.0", "1.0.0");
        world.files.insert(
            "Cargo.toml".to_owned(),
            format!("[package]\nname = \"{name}\"\ndescription = \"The {name}.\"\nhomepage = \"https://example.test/{name}\"\nlicense = \"MIT\"\n"),
        );
        worlds.push(world);
    }
    let tampered = worlds[0].id_of(velnor_release::ReleaseTarget::LinuxX64);
    let honest = worlds[0].bodies[&tampered].clone();
    worlds[0]
        .bodies
        .insert(tampered, [honest.as_slice(), b"x"].concat());
    let skipped = worlds[1].name_of(velnor_release::ReleaseTarget::MacosX64);
    worlds[1]
        .release
        .assets
        .retain(|asset| asset.name != skipped);
    for world in &worlds {
        add_world(&mut routes, world);
    }
    let server = start(routes);
    let run = Run::new("mixed", &text_of);
    let output = run.go_to_candidate(&server, &[]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    let skipped = worlds[1].name_of(velnor_release::ReleaseTarget::MacosX64);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("skip beta v1.0.0: missing {skipped}\ngamma: 1.0.0\n")
    );
    assert!(run.candidate_formula("gamma").is_some());
    assert!(run.candidate_formula("alpha").is_none());
    assert!(run.candidate_formula("beta").is_none());
    assert_eq!(run.outputs(), "any_changed=true\n");
}
