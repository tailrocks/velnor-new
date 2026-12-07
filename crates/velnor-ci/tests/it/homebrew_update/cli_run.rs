// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use velnor_ci::homebrew_verify::{HomebrewVerifyError, check_case_collisions};

use super::cli_server::{
    GH_VERSION, Routes, Run, Server, TOKEN, add_raw, add_recorded_taskrock_files, add_world,
    contents, exists, start, text,
};
use super::world::{COMMIT, RENDER_ORDER, TASKROCK_IDENTITY, World, document, platforms};

fn setup(name: &str) -> (Run, Server, World) {
    let world = World::taskrock();
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    add_recorded_taskrock_files(&mut routes);
    let server = start(routes);
    let run = Run::new(name, &document(TASKROCK_IDENTITY, &platforms("taskrock")));
    (run, server, world)
}

fn listing(directory: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn assert_nothing_in(directory: &Path) {
    assert_eq!(
        listing(directory),
        Vec::<String>::new(),
        "{}",
        directory.display()
    );
}

fn never_asks_for_latest(server: &Server) {
    assert!(
        server
            .requests()
            .iter()
            .all(|target| !target.contains("/releases/latest")),
        "{:?}",
        server.requests()
    );
}

#[test]
fn cli_the_first_run_writes_the_candidate_and_a_rerun_over_it_changes_nothing() {
    let (run, server, world) = setup("first-run");
    let first = run.go_to_candidate(&server, &["--formula", "taskrock", "--tag", "v0.4.1"]);
    assert!(first.status.success(), "{}", text(&first));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
    assert_eq!(listing(&run.candidate), ["Formula"]);
    assert_eq!(listing(&run.candidate.join("Formula")), ["taskrock.rb"]);
    assert_eq!(run.outputs(), "any_changed=true\n");
    assert_nothing_in(&run.checkout.join("Formula"));

    run.existing("taskrock", &world.expected("taskrock"));
    let second_candidate = run.root().join("second-candidate");
    let second = run
        .command(
            &server,
            &["--candidate-dir", &second_candidate.to_string_lossy()],
        )
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(second.status.success(), "{}", text(&second));
    assert!(!exists(&second_candidate));
    assert_eq!(run.outputs(), "any_changed=true\nany_changed=false\n");
    assert_eq!(run.shim_calls().len(), 8);
    never_asks_for_latest(&server);
}

#[test]
fn cli_the_attestation_tool_is_called_with_the_pinned_arguments_and_the_token_only_in_its_environment()
 {
    let (run, server, world) = setup("shim");
    let output = run.go_to_candidate(&server, &["--formula", "taskrock", "--tag", "v0.4.1"]);
    assert!(output.status.success(), "{}", text(&output));
    let calls = run.shim_calls();
    assert_eq!(calls.len(), 4);
    let gh = format!("gh@{GH_VERSION}");
    let pinned = [
        "--no-config",
        "--no-env",
        "--no-hooks",
        "exec",
        gh.as_str(),
        "--",
        "gh",
        "attestation",
        "verify",
    ];
    let trailer = [
        "--repo",
        "tailrocks/taskrock",
        "--signer-workflow",
        "tailrocks/taskrock/.github/workflows/release.yml",
        "--source-digest",
        COMMIT,
        "--signer-digest",
        COMMIT,
        "--deny-self-hosted-runners",
    ];
    for (call, target) in calls.iter().zip(RENDER_ORDER) {
        assert_eq!(call.args[..9], pinned);
        assert_eq!(
            Path::new(&call.args[9])
                .file_name()
                .and_then(|name| name.to_str()),
            Some(world.name_of(target).as_str())
        );
        assert_eq!(call.args[10..], trailer);
        assert!(!call.args.iter().any(|argument| argument == "--source-ref"));
        assert_eq!(call.gh_token, TOKEN);
        assert_eq!(call.github_token, "unset");
        assert!(call.args.iter().all(|argument| !argument.contains(TOKEN)));
    }
}

#[test]
fn cli_a_failed_verification_writes_no_candidate_keeps_the_formula_and_never_prints_the_token() {
    let (run, server, world) = setup("failed");
    let older = world.expected("taskrock").replace("v0.4.1", "v0.4.0");
    let path = run.existing("taskrock", &older);
    let output = run
        .command(
            &server,
            &["--candidate-dir", &run.candidate.to_string_lossy()],
        )
        .env("SHIM_MODE", "leak")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(output.status.code(), Some(1));
    assert!(!text(&output).contains(TOKEN), "{}", text(&output));
    assert!(!exists(&run.candidate));
    assert_eq!(fs::read_to_string(path).ok(), Some(older));
    assert_eq!(run.outputs(), "any_changed=false\n");
}

#[test]
fn cli_a_refused_invocation_makes_no_request_and_creates_nothing() {
    type Tweak = fn(&mut std::process::Command, &Server);
    let table: Vec<(&str, &[&str], Tweak)> = vec![
        ("a tag without a formula", &["--tag", "v0.4.1"], |_, _| {}),
        (
            "an empty formula with a tag",
            &["--formula", "", "--tag", "v0.4.1"],
            |_, _| {},
        ),
        (
            "a formula the config does not list",
            &["--formula", "nope"],
            |_, _| {},
        ),
        ("a plain-http API", &[], |command, _| {
            command.env("GITHUB_API_URL", "http://example.com");
        }),
        (
            "a plain-http API that reaches the server",
            &[],
            |command, server| {
                command.env("GITHUB_API_URL", server.api_on_another_loopback_address());
            },
        ),
        ("a repository that is not a tap", &[], |command, _| {
            command.env("GITHUB_REPOSITORY", "tailrocks/tools");
        }),
        ("no repository", &[], |command, _| {
            command.env_remove("GITHUB_REPOSITORY");
        }),
        ("no token", &[], |command, _| {
            command.env_remove("GITHUB_TOKEN");
        }),
        ("no pinned gh version", &[], |command, _| {
            command.env_remove("VELNOR_GH_VERSION");
        }),
    ];
    for (case, args, tweak) in table {
        let (run, server, _) = setup("refused");
        let mut command = run.command(&server, args);
        command.args(["--candidate-dir", &run.candidate.to_string_lossy()]);
        tweak(&mut command, &server);
        let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(output.status.code(), Some(1), "{case}: {}", text(&output));
        assert_eq!(server.requests(), Vec::<String>::new(), "{case}");
        assert!(!exists(&run.candidate), "{case}");
        assert_nothing_in(&run.checkout.join("Formula"));
        assert_eq!(run.shim_calls(), Vec::new(), "{case}");
    }
}

#[test]
fn cli_case_collisions_are_refused_before_requests_or_writes() -> std::io::Result<()> {
    let (run, server, _) = setup("case-collision");
    let probe = run.root().join("case-sensitivity-probe");
    fs::create_dir(&probe)?;
    fs::write(probe.join("a"), "")?;
    let case_sensitive = !probe.join("A").exists();
    fs::remove_dir_all(&probe)?;

    let colliding_paths = ["Formula/taskrock.rb", "formula/taskrock.rb"];
    if !case_sensitive {
        assert!(matches!(
            check_case_collisions(colliding_paths),
            Err(HomebrewVerifyError::CaseCollision { .. })
        ));
        return Ok(());
    }

    fs::create_dir(run.checkout.join("formula"))?;
    fs::write(run.checkout.join("Formula/taskrock.rb"), "first")?;
    fs::write(run.checkout.join("formula/taskrock.rb"), "second")?;
    let candidate = run.candidate.to_string_lossy().into_owned();
    let output = run
        .command(
            &server,
            &[
                "--candidate-dir",
                &candidate,
                "--formula",
                "taskrock",
                "--tag",
                "v0.4.1",
            ],
        )
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output).contains("differ only in case"),
        "{}",
        text(&output)
    );
    assert_eq!(server.requests(), Vec::<String>::new());
    assert!(!exists(&run.candidate));
    assert_eq!(run.outputs(), "");
    assert_eq!(run.shim_calls(), Vec::new());
    Ok(())
}

#[test]
fn cli_case_collisions_outside_managed_paths_do_not_refuse_updates() -> std::io::Result<()> {
    let (run, server, world) = setup("unmanaged-case-collision");
    let probe = run.root().join("case-sensitivity-probe");
    fs::create_dir(&probe)?;
    fs::write(probe.join("a"), "")?;
    let case_sensitive = !probe.join("A").exists();
    fs::remove_dir_all(&probe)?;
    if !case_sensitive {
        return Ok(());
    }

    fs::create_dir(run.checkout.join("Docs"))?;
    fs::create_dir(run.checkout.join("docs"))?;
    fs::write(run.checkout.join("Docs/guide.md"), "first")?;
    fs::write(run.checkout.join("docs/guide.md"), "second")?;
    let output = run
        .command(&server, &["--formula", "taskrock", "--tag", "v0.4.1"])
        .output()?;
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
    assert_eq!(run.outputs(), "any_changed=true\n");
    Ok(())
}

#[test]
fn cli_the_formula_installs_under_the_tap_it_runs_in() {
    let (run, server, world) = setup("other-tap");
    let output = run
        .command(
            &server,
            &["--candidate-dir", &run.candidate.to_string_lossy()],
        )
        .env("GITHUB_REPOSITORY", "acme/homebrew-tools")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(
            world
                .expected("taskrock")
                .replace("tailrocks/tap/taskrock", "acme/tools/taskrock")
        )
    );
}

#[test]
fn cli_the_default_candidate_directory_is_candidate_under_the_system_temporary_directory() {
    let (run, server, world) = setup("default-candidate");
    let temporary = run.root().join("tmp");
    fs::create_dir(&temporary).unwrap_or_else(|e| unreachable!("{e}"));
    let output = run
        .command(&server, &[])
        .env("TMPDIR", &temporary)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{}", text(&output));
    let written = fs::read_to_string(temporary.join("candidate/Formula/taskrock.rb")).ok();
    assert_eq!(written, Some(world.expected("taskrock")));
    assert_nothing_in(&run.checkout.join("Formula"));

    let inside = run.checkout.join("tmp");
    fs::create_dir(&inside).unwrap_or_else(|e| unreachable!("{e}"));
    let refused = run
        .command(&server, &[])
        .env("TMPDIR", &inside)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(refused.status.code(), Some(1));
    assert_nothing_in(&inside);
}

#[test]
fn cli_a_formula_above_one_mebibyte_leaves_no_candidate() {
    let world = World::taskrock();
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    let huge = format!(
        "[package]\nname = \"taskrock\"\ndescription = \"Taskrock.\"\nlicense = \"MIT\"\nhomepage = \"https://example.test/{}\"\n",
        "h".repeat(1 << 20)
    );
    add_raw(
        &mut routes,
        &format!("/repos/tailrocks/taskrock/contents/crates/taskrock/Cargo.toml?ref={COMMIT}"),
        &contents(&huge),
        false,
    );
    let server = start(routes);
    let run = Run::new("huge", &document(TASKROCK_IDENTITY, &platforms("taskrock")));
    let output = run.go_to_candidate(&server, &[]);
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(!exists(&run.candidate));
    assert_eq!(run.outputs(), "any_changed=false\n");
}

#[test]
fn cli_the_command_lists_update_and_exits_one_for_a_tag_without_a_formula() {
    let (run, _server, _) = setup("help");
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["homebrew", "--help"])
        .env_clear()
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("update"));
    let bare = std::process::Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["homebrew", "update", "--tag", "v1"])
        .env_clear()
        .current_dir(&run.checkout)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(bare.status.code(), Some(1));
}

#[test]
fn cli_an_attestation_of_another_commit_is_refused_and_one_of_a_branch_is_not() {
    let (run, server, world) = setup("attested-commit");
    let wrong = run
        .command(
            &server,
            &["--candidate-dir", &run.candidate.to_string_lossy()],
        )
        .env("SHIM_ATTESTED_DIGEST", "f".repeat(40))
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(wrong.status.code(), Some(1), "{}", text(&wrong));
    assert!(!exists(&run.candidate));
    let branch = run
        .command(
            &server,
            &["--candidate-dir", &run.candidate.to_string_lossy()],
        )
        .env("SHIM_ATTESTED_REF", "refs/heads/main")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(branch.status.success(), "{}", text(&branch));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
}

#[test]
fn cli_a_formula_or_config_directory_that_is_a_symbolic_link_is_refused_before_any_request() {
    for linked in ["Formula", ".velnor"] {
        let (run, server, world) = setup("linked-directory");
        let outside = run.root().join("outside");
        fs::create_dir(&outside).unwrap_or_else(|e| unreachable!("{e}"));
        let inside = run.checkout.join(linked);
        if linked == "Formula" {
            fs::remove_dir(&inside).unwrap_or_else(|e| unreachable!("{e}"));
            fs::write(
                outside.join("taskrock.rb"),
                world.expected("taskrock").replace("v0.4.1", "v0.4.0"),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        } else {
            fs::rename(&inside, outside.join("moved")).unwrap_or_else(|e| unreachable!("{e}"));
            fs::copy(
                outside.join("moved/homebrew.toml"),
                outside.join("homebrew.toml"),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        }
        std::os::unix::fs::symlink(&outside, &inside).unwrap_or_else(|e| unreachable!("{e}"));
        let output = run.go_to_candidate(&server, &[]);
        assert_eq!(output.status.code(), Some(1), "{linked}: {}", text(&output));
        assert_eq!(server.requests(), Vec::<String>::new(), "{linked}");
        assert!(!exists(&run.candidate), "{linked}");
    }
}
