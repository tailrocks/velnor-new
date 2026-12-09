// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cli_verified::text;
use super::fixture::{FORMULA, Harness, Scene, add_blob, base_files, newer, older, symlink};
use crate::homebrew_update::world::World;
use crate::io::Repo;

struct Row {
    label: &'static str,
    expect: &'static str,
    prepare: fn(&Repo),
    edit: fn(&Repo),
}

const ROWS: [Row; 13] = [
    Row {
        label: "a new alias for a managed name",
        expect: "Aliases/taskrock",
        prepare: |_| (),
        edit: |repo| repo.write("Aliases/taskrock", "other\n"),
    },
    Row {
        label: "a rename key for a managed name",
        expect: "formula_renames.json",
        prepare: |_| (),
        edit: |repo| {
            repo.write(
                "formula_renames.json",
                "{\"taskrock\":\"acme/tap/other\"}\n",
            );
        },
    },
    Row {
        label: "a migration key for a managed name",
        expect: "tap_migrations.json",
        prepare: |_| (),
        edit: |repo| repo.write("tap_migrations.json", "{\"taskrock\":\"acme/other\"}\n"),
    },
    Row {
        label: "a top-level formula file",
        expect: "taskrock.rb",
        prepare: |_| (),
        edit: |repo| repo.write("taskrock.rb", "class Taskrock < Formula\nend\n"),
    },
    Row {
        label: "a file under HomebrewFormula",
        expect: "HomebrewFormula/x.rb",
        prepare: |_| (),
        edit: |repo| repo.write("HomebrewFormula/x.rb", "class X < Formula\nend\n"),
    },
    Row {
        label: "a sharded duplicate already in the base",
        expect: "Formula/a/taskrock.rb",
        prepare: |repo| repo.write("Formula/a/taskrock.rb", "class Taskrock < Formula\nend\n"),
        edit: |repo| repo.write("README.md", "changed\n"),
    },
    Row {
        label: "a symlinked resolver file already in the base",
        expect: "formula_renames.json",
        prepare: |repo| symlink(repo, "README.md", "formula_renames.json"),
        edit: |repo| repo.write("README.md", "changed\n"),
    },
    Row {
        label: "a symlinked Aliases directory already in the base",
        expect: "Aliases",
        prepare: |repo| symlink(repo, "README.md", "Aliases"),
        edit: |repo| repo.write("README.md", "changed\n"),
    },
    Row {
        label: "a migration key already in the base",
        expect: "tap_migrations.json",
        prepare: |repo| repo.write("tap_migrations.json", "{\"taskrock\":\"acme/other\"}\n"),
        edit: |repo| repo.write("README.md", "changed\n"),
    },
    Row {
        label: "an unreadable rename file already in the base",
        expect: "formula_renames.json",
        prepare: |repo| repo.write("formula_renames.json", "not json\n"),
        edit: |repo| repo.write("README.md", "changed\n"),
    },
    Row {
        label: "an upper-case migration file",
        expect: "TAP_MIGRATIONS.json",
        prepare: |_| (),
        edit: |repo| repo.write("TAP_MIGRATIONS.json", "{\"taskrock\":\"acme/other\"}\n"),
    },
    Row {
        label: "an upper-case migration file already in the base",
        expect: "TAP_MIGRATIONS.json",
        prepare: |repo| repo.write("TAP_MIGRATIONS.json", "{\"taskrock\":\"acme/other\"}\n"),
        edit: |repo| repo.write("README.md", "changed\n"),
    },
    Row {
        label: "two entries that differ only in case already in the base",
        expect: "differ only in case",
        prepare: |repo| {
            add_blob(repo, "notes/A.md", "a\n");
            add_blob(repo, "notes/a.md", "b\n");
        },
        edit: |repo| {
            repo.write_unstaged("README.md", "changed\n");
            add_blob(repo, "README.md", "changed\n");
        },
    },
];

#[test]
fn cli_a_change_that_could_resolve_a_managed_name_elsewhere_is_refused_with_no_formula_changed() {
    for (index, row) in ROWS.iter().enumerate() {
        let world = World::taskrock();
        let harness = Harness::new(&format!("resolver-{index}"), &[&world]);
        let scene = Scene::merged_over(
            &format!("resolver-{index}"),
            &base_files(None),
            row.prepare,
            row.edit,
        );
        let output = harness.verify(&scene, "taskrock");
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

fn proposal_scene(name: &str, with_readme: bool) -> Scene {
    Scene::merged(name, &base_files(Some(&older())), |repo| {
        repo.write(FORMULA, &newer());
        if with_readme {
            repo.write("README.md", "changed\n");
        }
    })
}

#[test]
fn cli_a_formula_proposal_branch_cannot_carry_another_file_while_an_ordinary_one_can() {
    let world = World::taskrock();
    let ordinary = Harness::new("proposal-ordinary", &[&world]);
    let output = ordinary.verify(&proposal_scene("proposal-ordinary", true), "taskrock");
    assert!(output.status.success(), "{}", text(&output));
    assert!(ordinary.outputs().contains("formula-taskrock=changed\n"));

    let mut proposal = Harness::new("proposal-extra", &[&world]);
    let scene = proposal_scene("proposal-extra", true);
    proposal.write_event(&scene, "velnor/formula/taskrock", "tailrocks/homebrew-tap");
    let output = proposal.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1), "{}", text(&output));
    assert!(text(&output).contains("velnor/formula/taskrock"));
    proposal.nothing_written();

    let mut clean = Harness::new("proposal-clean", &[&world]);
    let scene = proposal_scene("proposal-clean", false);
    clean.write_event(&scene, "velnor/formula/taskrock", "tailrocks/homebrew-tap");
    let output = clean.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));

    let mut fork = Harness::new("proposal-fork", &[&world]);
    let scene = proposal_scene("proposal-fork", true);
    fork.write_event(&scene, "velnor/formula/taskrock", "someone/homebrew-tap");
    let output = fork.verify(&scene, "taskrock");
    assert!(output.status.success(), "{}", text(&output));
}
