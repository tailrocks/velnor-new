// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use super::edited_newer;
use super::fixture::{
    CONFIG_PATH, FORMULA, Harness, Scene, VELNOR_GEN_IDENTITY, WORKFLOW, base_files, named_config,
    newer, older, taskrock_named, two_formula_config, with_packages,
};
use crate::homebrew_update::world::{TASKROCK_IDENTITY, World};
use crate::io::Repo;

pub(super) fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn listing(path: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn cli_a_verified_formula_is_staged_reported_and_recorded_in_the_lower_case_tap() {
    let world = World::taskrock();
    let mut harness = Harness::new("verified", &[&world]);
    "Acme/homebrew-Tools".clone_into(&mut harness.repository);
    let head = newer().replace("tailrocks/tap/taskrock", "Acme/Tools/taskrock");
    let scene = Scene::merged("verified", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &head);
    });
    harness.write_event(&scene, "feature", "Acme/homebrew-Tools");
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
    let record = harness.record();
    assert_eq!(
        harness.outputs(),
        format!(
            "formula-taskrock=changed\ntap=acme/tools\ntap_dir=acme/homebrew-tools\ndetect_record={}\n",
            record.display()
        )
    );
    assert_eq!(
        harness.staged("acme/homebrew-tools", "taskrock"),
        Some(head)
    );
    let staged = harness
        .taps()
        .join("acme/homebrew-tools/Formula/taskrock.rb");
    let metadata = fs::symlink_metadata(&staged).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(metadata.is_file());
    assert_eq!(metadata.permissions().mode() & 0o777, 0o644);
    assert_eq!(harness.attestations(), 4);
    let rows: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&record).unwrap_or_default())
            .unwrap_or_else(|e| unreachable!("{e}"));
    let rows = rows.as_array().unwrap_or_else(|| unreachable!("an array"));
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row["tag"].is_null()));
    assert!(rows.iter().all(|row| row["expected"] == "0.4.1"));
}

#[test]
fn cli_refuses_a_merge_commit_whose_parents_do_not_match_the_event_shas() {
    let world = World::taskrock();
    let mut harness = Harness::new("event-sha-mismatch", &[&world]);
    let scene = Scene::merged("event-sha-mismatch", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    harness.write_event_text(&format!(
        "{{\"pull_request\":{{\"base\":{{\"sha\":\"{}\"}},\"head\":{{\"sha\":\"{}\",\"ref\":\"feature\",\"repo\":{{\"full_name\":\"tailrocks/homebrew-tap\"}}}}}}}}",
        scene.commit("HEAD^1"), scene.commit("HEAD")
    ));
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("head SHA does not match"),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}

#[test]
fn cli_a_formula_named_tap_keeps_the_formula_output_and_the_tap_output() {
    let world = taskrock_named("tap");
    let harness = Harness::new("named-tap", &[&world]);
    let base = [
        (CONFIG_PATH, named_config("tap")),
        (WORKFLOW, "name: check\n".to_owned()),
        ("README.md", "tap\n".to_owned()),
    ];
    let head = world.updated_text();
    let scene = Scene::merged("named-tap", &base, |repo| {
        repo.write("Formula/tap.rb", &head);
    });
    let output = harness.verify(&scene, "tap");
    assert!(output.status.success(), "{}", text(&output));
    let written = harness.outputs();
    assert!(written.contains("formula-tap=changed\n"), "{written}");
    assert!(written.contains("\ntap=tailrocks/tap\n"), "{written}");
}

#[test]
fn cli_only_the_changed_formula_contributes_linux_packages() {
    let (taskrock, velnor_gen) = (World::taskrock(), World::velnor_gen());
    let harness = Harness::new("packages", &[&taskrock, &velnor_gen]);
    let config = two_formula_config(
        &with_packages(TASKROCK_IDENTITY, &["libssl-dev"]),
        &with_packages(VELNOR_GEN_IDENTITY, &["zlib1g-dev"]),
    );
    let base = [
        (CONFIG_PATH, config),
        (WORKFLOW, "name: check\n".to_owned()),
    ];
    let scene = Scene::merged("packages", &base, |repo| {
        repo.write(FORMULA, &newer());
    });
    let output = harness.verify(&scene, "taskrock,velnor-gen");
    assert!(output.status.success(), "{}", text(&output));
    let written = harness.outputs();
    assert!(written.contains("linux_packages=libssl-dev\n"), "{written}");
    assert!(!written.contains("zlib1g-dev"), "{written}");
    assert!(!written.contains("formula-velnor-gen"), "{written}");
}

#[test]
fn cli_a_failing_formula_does_not_stop_the_others_and_nothing_is_written() {
    let (taskrock, velnor_gen) = (World::taskrock(), World::velnor_gen());
    let harness = Harness::new("one-fails", &[&taskrock, &velnor_gen]);
    let base = [
        (
            CONFIG_PATH,
            two_formula_config(TASKROCK_IDENTITY, VELNOR_GEN_IDENTITY),
        ),
        (WORKFLOW, "name: check\n".to_owned()),
    ];
    let good = velnor_gen.expected("velnor-gen");
    let scene = Scene::merged("one-fails", &base, |repo| {
        repo.write_all(&[(FORMULA, &edited_newer()), ("Formula/velnor-gen.rb", &good)]);
    });
    let output = harness.verify(&scene, "taskrock,velnor-gen");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("taskrock"));
    let requests = harness.server.requests();
    for release in [
        "/repos/tailrocks/taskrock/releases/tags/v0.4.1",
        "/repos/tailrocks/velnor-new/releases/tags/tools-v0.1.118",
    ] {
        assert!(
            requests.iter().any(|request| request == release),
            "{release}"
        );
    }
    harness.nothing_written();
}

#[test]
fn cli_a_checkout_that_is_not_a_pull_request_merge_commit_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("single-parent", &[&world]);
    let scene = Scene::single_parent("single-parent", &base_files(Some(&newer())));
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output).contains("merge commit"), "{}", text(&output));
    harness.nothing_written();
}

#[test]
fn cli_requires_an_event_before_opening_the_checkout() {
    let world = World::taskrock();
    let harness = Harness::new("missing-event", &[&world]);
    let scene = Scene::single_parent("missing-event", &base_files(Some(&older())));
    let output = harness
        .command(&scene, &["--gated=taskrock"])
        .env_remove("GITHUB_EVENT_PATH")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("set GITHUB_EVENT_PATH to the pull request event"),
        "{}",
        text(&output)
    );
    assert_eq!(harness.git_log(), "");
    harness.nothing_written();
}

#[test]
fn cli_requires_both_event_shas_before_opening_the_checkout() {
    for missing in ["base", "head"] {
        let world = World::taskrock();
        let mut harness = Harness::new(&format!("missing-{missing}-sha"), &[&world]);
        let scene = Scene::single_parent("missing-event-sha", &base_files(Some(&older())));
        let sha = scene.commit("HEAD");
        let event = match missing {
            "base" => format!(
                "{{\"pull_request\":{{\"base\":{{}},\"head\":{{\"sha\":\"{sha}\",\"ref\":\"feature\",\"repo\":{{\"full_name\":\"tailrocks/homebrew-tap\"}}}}}}}}"
            ),
            _ => format!(
                "{{\"pull_request\":{{\"base\":{{\"sha\":\"{sha}\"}},\"head\":{{\"ref\":\"feature\",\"repo\":{{\"full_name\":\"tailrocks/homebrew-tap\"}}}}}}}}"
            ),
        };
        harness.write_event_text(&event);
        let output = harness
            .command(&scene, &["--gated=taskrock"])
            .output()
            .unwrap_or_else(|error| unreachable!("{error}"));
        assert_eq!(output.status.code(), Some(1), "{}", text(&output));
        assert!(
            text(&output).contains(
                "GITHUB_EVENT_PATH is not a pull request event with base.sha and head.sha"
            ),
            "{}",
            text(&output)
        );
        assert_eq!(harness.git_log(), "");
        harness.nothing_written();
    }
}

#[test]
fn cli_reads_the_pr_head_tree_without_base_only_resolver_files() {
    let world = World::taskrock();
    let harness = Harness::new("event-head-tree", &[&world]);
    let repo = Repo::new("event-head-tree");
    let base = base_files(Some(&older()));
    let files: Vec<(&str, &str)> = base
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    repo.write_all(&files);
    repo.commit();
    repo.git(&["branch", "-M", "main"]);
    repo.git(&["checkout", "--quiet", "-b", "topic"]);
    repo.write(FORMULA, &newer());
    repo.commit();
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("taskrock.rb", "class Taskrock < Formula\nend\n");
    repo.commit();
    repo.git(&[
        "-c",
        "user.name=lab",
        "-c",
        "user.email=lab@example.com",
        "-c",
        "commit.gpgsign=false",
        "merge",
        "--quiet",
        "--no-ff",
        "--message",
        "merge",
        "topic",
    ]);
    let scene = Scene { repo };
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
}

#[test]
fn cli_verifies_a_divergent_merge_in_a_shallow_checkout_without_a_merge_base() {
    let world = World::taskrock();
    let mut harness = Harness::new("shallow-merge", &[&world]);
    let scene = Scene::merged("shallow-merge", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    harness.write_event(&scene, "feature", "tailrocks/homebrew-tap");
    let checkout = harness.root().join("shallow-checkout");
    let source = format!("file://{}", scene.root().display());
    let clone = Command::new("git")
        .args(["clone", "--quiet", "--depth", "2", &source])
        .arg(&checkout)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(clone.status.success(), "{}", text(&clone));
    let checkout_git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(&checkout)
            .args(args)
            .output()
            .unwrap_or_else(|error| unreachable!("{error}"))
    };
    let (base, head) = scene.event_shas();
    let merge_base = checkout_git(&["merge-base", &base, &head]);
    assert!(!merge_base.status.success(), "{}", text(&merge_base));
    let output = harness
        .command(
            &scene,
            &[
                "--gated=taskrock",
                "--stage-taps-under",
                &harness.taps().to_string_lossy(),
                "--detect-record",
                &harness.record().to_string_lossy(),
            ],
        )
        .current_dir(&checkout)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "taskrock"),
        Some(newer())
    );
}

#[test]
fn cli_no_git_child_sees_the_token() {
    let world = World::taskrock();
    let harness = Harness::new("git-env", &[&world]);
    let scene = Scene::merged("git-env", &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
    });
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    let log = harness.git_log();
    assert!(log.contains("call\n"));
    assert!(log.contains("github_token:unset\n"));
    assert!(!log.contains("recorded-token"));
    assert!(log.contains("arg:--ignore-submodules=none\n"));
    assert!(log.contains("arg:core.hooksPath=/dev/null\n"));
}

#[test]
fn cli_staging_holds_only_the_verified_bytes_replaces_a_stale_stage_and_refuses_a_tap_that_exists()
{
    let world = World::taskrock();
    let harness = Harness::new("staging", &[&world]);
    let mut base = base_files(Some(&older()));
    base.push((
        "tap_migrations.json",
        "{\"other\":\"acme/tap\"}\n".to_owned(),
    ));
    base.push((
        "Formula/a/other.rb",
        "class Other < Formula\nend\n".to_owned(),
    ));
    let scene = Scene::merged("staging", &base, |repo| {
        repo.write(FORMULA, &newer());
    });
    let stale = harness.taps().join("tailrocks/.velnor-stage-homebrew-tap");
    fs::create_dir_all(&stale).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(stale.join("junk"), "junk").unwrap_or_else(|e| unreachable!("{e}"));
    let first = harness.verify(&scene, "taskrock");
    assert!(first.status.success(), "{}", text(&first));
    let tap = harness.taps().join("tailrocks/homebrew-tap");
    assert_eq!(listing(&tap), ["Formula"]);
    assert_eq!(listing(&tap.join("Formula")), ["taskrock.rb"]);
    assert_eq!(listing(&harness.taps().join("tailrocks")), ["homebrew-tap"]);
    let written = harness.outputs();
    let second = harness.verify(&scene, "taskrock");
    assert_eq!(second.status.code(), Some(1), "{}", text(&second));
    assert_eq!(harness.outputs(), written);
    assert_eq!(
        harness.staged("tailrocks/homebrew-tap", "taskrock"),
        Some(newer())
    );
}
