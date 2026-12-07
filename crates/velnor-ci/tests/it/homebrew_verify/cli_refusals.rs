// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cli_verified::text;
use super::edited_newer;
use super::fixture::{
    CONFIG_PATH, FORMULA, Harness, Scene, WORKFLOW, add_blob, base_files, gitlink, newer, older,
    remove, symlink, taskrock_config,
};
use crate::homebrew_update::world::World;
use crate::io::Repo;

#[test]
fn cli_refuses_malformed_event_shas_before_running_git() {
    let world = World::taskrock();
    let mut harness = Harness::new("malformed-event-head-sha", &[&world]);
    let scene = Scene::single_parent("malformed-event-head-sha", &base_files(Some(&older())));
    let valid_sha = scene.commit("HEAD");
    harness.write_event_text(&format!(
        "{{\"pull_request\":{{\"base\":{{\"sha\":\"{valid_sha}\"}},\"head\":{{\"sha\":\"--upload-pack=x\",\"ref\":\"feature\",\"repo\":{{\"full_name\":\"tailrocks/homebrew-tap\"}}}}}}}}"
    ));
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains("malformed head.sha"),
        "{}",
        text(&output)
    );
    assert_eq!(harness.git_log(), "");
    harness.nothing_written();
}

#[test]
fn cli_a_symlinked_config_blob_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("symlinked-config", &[&world]);
    let scene = Scene::merged_over(
        "symlinked-config",
        &base_files(Some(&older())),
        |repo| symlink(repo, "README.md", CONFIG_PATH),
        |repo| repo.write(FORMULA, &newer()),
    );
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains(&format!("{CONFIG_PATH} has unsupported Git mode 120000")),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}

#[test]
fn cli_a_gitlink_at_the_base_config_path_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("gitlink-config", &[&world]);
    let repo = Repo::new("gitlink-config");
    let base = base_files(Some(&older()));
    let files: Vec<(&str, &str)> = base
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    repo.write_all(&files);
    repo.commit();
    let base_commit = std::process::Command::new("git")
        .arg("-C")
        .arg(repo.root())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(base_commit.status.success(), "git rev-parse HEAD");
    let base_sha = String::from_utf8_lossy(&base_commit.stdout)
        .trim()
        .to_owned();
    repo.git(&["rm", "--cached", "--quiet", "--force", CONFIG_PATH]);
    let cacheinfo = format!("160000,{base_sha},{CONFIG_PATH}");
    repo.git(&["update-index", "--add", "--cacheinfo", &cacheinfo]);
    repo.commit();
    repo.git(&["branch", "-M", "main"]);
    repo.git(&["checkout", "--quiet", "-b", "topic"]);
    repo.write_unstaged(FORMULA, &newer());
    repo.git(&["add", FORMULA]);
    repo.commit();
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write_unstaged("later.txt", "later\n");
    repo.git(&["add", "later.txt"]);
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
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(
        text(&output).contains(&format!(
            "{CONFIG_PATH} has unsupported Git mode 160000 at the base of the pull request"
        )),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}

#[test]
fn cli_a_base_formula_symlink_is_refused() {
    let world = World::taskrock();
    let harness = Harness::new("symlinked-base-formula", &[&world]);
    let scene = Scene::merged_over(
        "symlinked-base-formula",
        &base_files(Some(&older())),
        |repo| symlink(repo, "README.md", FORMULA),
        |repo| {
            remove(repo, FORMULA);
            repo.write(FORMULA, &newer());
        },
    );
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains(FORMULA), "{}", text(&output));
    assert!(
        text(&output).contains("unsupported Git mode 120000"),
        "{}",
        text(&output)
    );
    harness.nothing_written();
}

#[test]
fn cli_accepts_an_executable_base_config_as_a_regular_file() {
    let world = World::taskrock();
    let harness = Harness::new("executable-config", &[&world]);
    let scene = Scene::merged_over(
        "executable-config",
        &base_files(Some(&older())),
        |repo| repo.make_executable(CONFIG_PATH),
        |repo| repo.write(FORMULA, &newer()),
    );
    let output = harness.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "taskrock: verified 0.4.1\n"
    );
    assert!(harness.outputs().contains("formula-taskrock=changed\n"));
}

#[derive(Clone, Copy)]
enum Base {
    Empty,
    Older,
    Newer,
    Edited,
}

struct Row {
    label: &'static str,
    base: Base,
    gated: &'static str,
    expect: &'static str,
    edit: fn(&Repo),
}

fn base_of(base: Base) -> Vec<(&'static str, String)> {
    match base {
        Base::Empty => base_files(None),
        Base::Older => base_files(Some(&older())),
        Base::Newer => base_files(Some(&newer())),
        Base::Edited => base_files(Some(&edited_newer())),
    }
}

const REFUSALS: [Row; 19] = [
    Row {
        label: "a stray file under Formula",
        base: Base::Older,
        gated: "taskrock",
        expect: "Formula/sub/x.rb",
        edit: |repo| repo.write("Formula/sub/x.rb", "class X < Formula\nend\n"),
    },
    Row {
        label: "a symlinked formula",
        base: Base::Older,
        gated: "taskrock",
        expect: FORMULA,
        edit: |repo| symlink(repo, "README.md", FORMULA),
    },
    Row {
        label: "an executable formula",
        base: Base::Older,
        gated: "taskrock",
        expect: FORMULA,
        edit: |repo| {
            repo.write(FORMULA, &newer());
            repo.make_executable(FORMULA);
        },
    },
    Row {
        label: "a file named Formula",
        base: Base::Empty,
        gated: "taskrock",
        expect: "Formula is not",
        edit: |repo| repo.write("Formula", "text\n"),
    },
    Row {
        label: "a symlink named Formula",
        base: Base::Empty,
        gated: "taskrock",
        expect: "Formula is not",
        edit: |repo| symlink(repo, "README.md", "Formula"),
    },
    Row {
        label: "a gitlink named Formula with submodule ignore all",
        base: Base::Empty,
        gated: "taskrock",
        expect: "Formula is not",
        edit: |repo| {
            repo.write(
                    ".gitmodules",
                    "[submodule \"qualification/fixtures/submodule\"]\n\tpath = Formula\n\turl = ./sub\n\tignore = all\n",
                );
            repo.git(&[
                "config",
                "submodule.qualification/fixtures/submodule.ignore",
                "all",
            ]);
            gitlink(repo, "Formula");
        },
    },
    Row {
        label: "a formula the config does not list",
        base: Base::Older,
        gated: "taskrock",
        expect: "formula other",
        edit: |repo| repo.write("Formula/other.rb", "class Other < Formula\nend\n"),
    },
    Row {
        label: "a formula the workflow does not gate",
        base: Base::Older,
        gated: "",
        expect: "formula taskrock",
        edit: |repo| repo.write(FORMULA, &newer()),
    },
    Row {
        label: "a formula together with the config",
        base: Base::Older,
        gated: "taskrock",
        expect: CONFIG_PATH,
        edit: |repo| {
            repo.write(FORMULA, &newer());
            repo.write(CONFIG_PATH, &format!("{}\n", taskrock_config()));
        },
    },
    Row {
        label: "a formula together with another file under .velnor",
        base: Base::Older,
        gated: "taskrock",
        expect: ".velnor/extra.toml",
        edit: |repo| {
            repo.write(FORMULA, &newer());
            repo.write(".velnor/extra.toml", "x = 1\n");
        },
    },
    Row {
        label: "a formula together with a workflow",
        base: Base::Older,
        gated: "taskrock",
        expect: WORKFLOW,
        edit: |repo| {
            repo.write(FORMULA, &newer());
            repo.write(WORKFLOW, "name: changed\n");
        },
    },
    Row {
        label: "a hand-edited sha256",
        base: Base::Older,
        gated: "taskrock",
        expect: "formula taskrock",
        edit: |repo| repo.write(FORMULA, &edited_newer()),
    },
    Row {
        label: "a deleted listed formula",
        base: Base::Older,
        gated: "taskrock",
        expect: "formula taskrock",
        edit: |repo| remove(repo, FORMULA),
    },
    Row {
        label: "a same-version byte change",
        base: Base::Newer,
        gated: "taskrock",
        expect: "formula taskrock",
        edit: |repo| repo.write(FORMULA, &edited_newer()),
    },
    Row {
        label: "a same-version rewrite of an edited base",
        base: Base::Edited,
        gated: "taskrock",
        expect: "taskrock",
        edit: |repo| repo.write(FORMULA, &newer()),
    },
    Row {
        label: "a lower-case formula directory",
        base: Base::Older,
        gated: "taskrock",
        expect: "formula/w.rb",
        edit: |repo| add_blob(repo, "formula/w.rb", "class W < Formula\nend\n"),
    },
    Row {
        label: "a Ruby file under cmd",
        base: Base::Older,
        gated: "taskrock",
        expect: "cmd/x.rb",
        edit: |repo| repo.write("cmd/x.rb", "puts 1\n"),
    },
    Row {
        label: "a Ruby file under Casks",
        base: Base::Older,
        gated: "taskrock",
        expect: "Casks/x.rb",
        edit: |repo| repo.write("Casks/x.rb", "cask \"x\"\n"),
    },
    Row {
        label: "a formula and its lower-case twin",
        base: Base::Empty,
        gated: "taskrock",
        expect: "formula/a.rb",
        edit: |repo| {
            repo.write("Formula/a.rb", "class A < Formula\nend\n");
            add_blob(repo, "formula/a.rb", "class A < Formula\nend\n");
        },
    },
];

#[test]
fn cli_every_refused_change_exits_one_names_its_subject_and_writes_nothing() {
    for (index, row) in REFUSALS.iter().enumerate() {
        let world = World::taskrock();
        let harness = Harness::new(&format!("refusal-{index}"), &[&world]);
        let scene = Scene::merged(&format!("refusal-{index}"), &base_of(row.base), row.edit);
        let output = harness.verify(&scene, row.gated);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{}: {}",
            row.label,
            text(&output)
        );
        assert!(
            text(&output).contains(row.expect),
            "{}: {}",
            row.label,
            text(&output)
        );
        harness.nothing_written();
    }
}

struct Pass {
    label: &'static str,
    legacy: bool,
    edit: fn(&Repo),
}

fn passes() -> Vec<Pass> {
    vec![
        Pass {
            label: "only the README",
            legacy: false,
            edit: |repo| repo.write("README.md", "changed\n"),
        },
        Pass {
            label: "only the config",
            legacy: false,
            edit: |repo| repo.write(CONFIG_PATH, &format!("{}\n", taskrock_config())),
        },
        Pass {
            label: "only a workflow",
            legacy: false,
            edit: |repo| repo.write(WORKFLOW, "name: changed\n"),
        },
        Pass {
            label: "a deleted formula the config does not list",
            legacy: true,
            edit: |repo| remove(repo, "Formula/legacy.rb"),
        },
    ]
}

#[test]
fn cli_a_change_without_a_changed_formula_prints_no_formula_changed_and_stages_nothing() {
    for (index, pass) in passes().iter().enumerate() {
        let world = World::taskrock();
        let harness = Harness::new(&format!("pass-{index}"), &[&world]);
        let mut base = base_files(None);
        if pass.legacy {
            base.push((
                "Formula/legacy.rb",
                "class Legacy < Formula\nend\n".to_owned(),
            ));
        }
        let scene = Scene::merged(&format!("pass-{index}"), &base, pass.edit);
        let output = harness.verify(&scene, "taskrock");
        assert!(output.status.success(), "{}: {}", pass.label, text(&output));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "no formula changed\n",
            "{}",
            pass.label
        );
        assert_eq!(
            harness.outputs(),
            "tap=tailrocks/tap\ntap_dir=tailrocks/homebrew-tap\n",
            "{}",
            pass.label
        );
        assert!(!harness.taps().exists(), "{}", pass.label);
        assert!(!harness.record().exists(), "{}", pass.label);
        assert_eq!(
            harness.server.requests(),
            Vec::<String>::new(),
            "{}",
            pass.label
        );
    }
}
