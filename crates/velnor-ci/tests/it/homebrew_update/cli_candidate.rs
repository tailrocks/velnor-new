// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use super::cli_server::{Routes, Run, add_recorded_taskrock_files, add_world, exists, start, text};
use super::world::{TASKROCK_IDENTITY, World, document, platforms};

struct Case {
    name: &'static str,
    candidate: fn(&Run) -> PathBuf,
    prepare: fn(&Run),
}

fn nothing(_: &Run) {}

#[test]
fn cli_a_candidate_directory_that_is_unsafe_is_refused_before_any_request_and_nothing_changes() {
    let cases = [
        Case {
            name: "a directory that is not empty",
            candidate: |run| run.root().join("full"),
            prepare: |run| {
                fs::create_dir(run.root().join("full")).unwrap_or_else(|e| unreachable!("{e}"));
                fs::write(run.root().join("full/keep.txt"), "keep")
                    .unwrap_or_else(|e| unreachable!("{e}"));
            },
        },
        Case {
            name: "a symbolic link in the ancestors",
            candidate: |run| run.root().join("link/out"),
            prepare: |run| {
                fs::create_dir(run.root().join("real")).unwrap_or_else(|e| unreachable!("{e}"));
                symlink(run.root().join("real"), run.root().join("link"))
                    .unwrap_or_else(|e| unreachable!("{e}"));
            },
        },
        Case {
            name: "a symbolic link as the directory itself",
            candidate: |run| run.root().join("link"),
            prepare: |run| {
                fs::create_dir(run.root().join("real")).unwrap_or_else(|e| unreachable!("{e}"));
                symlink(run.root().join("real"), run.root().join("link"))
                    .unwrap_or_else(|e| unreachable!("{e}"));
            },
        },
        Case {
            name: "a regular file in the ancestors",
            candidate: |run| run.root().join("file/out"),
            prepare: |run| {
                fs::write(run.root().join("file"), "x").unwrap_or_else(|e| unreachable!("{e}"));
            },
        },
        Case {
            name: "a path inside the checkout",
            candidate: |run| run.checkout.join("out"),
            prepare: nothing,
        },
        Case {
            name: "the formula directory of the checkout",
            candidate: |run| run.checkout.join("Formula"),
            prepare: nothing,
        },
        Case {
            name: "the checkout itself",
            candidate: |run| run.checkout.clone(),
            prepare: nothing,
        },
        Case {
            name: "a parent of the checkout",
            candidate: |run| run.root(),
            prepare: nothing,
        },
        Case {
            name: "a parent component",
            candidate: |run| run.root().join("a/../out"),
            prepare: nothing,
        },
    ];
    for case in cases {
        let world = World::taskrock();
        let mut routes = Routes::new();
        add_world(&mut routes, &world);
        add_recorded_taskrock_files(&mut routes);
        let server = start(routes);
        let run = Run::new(
            "candidate",
            &document(TASKROCK_IDENTITY, &platforms("taskrock")),
        );
        let existing = world.expected("taskrock").replace("v0.4.1", "v0.4.0");
        let formula = run.existing("taskrock", &existing);
        (case.prepare)(&run);
        let before = snapshot(&run);
        let candidate = (case.candidate)(&run);
        let output = run
            .command(&server, &["--candidate-dir", &candidate.to_string_lossy()])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(
            output.status.code(),
            Some(1),
            "{}: {}",
            case.name,
            text(&output)
        );
        assert!(server.requests().is_empty(), "{}", case.name);
        assert_eq!(
            fs::read_to_string(&formula).ok(),
            Some(existing),
            "{}",
            case.name
        );
        assert_eq!(snapshot(&run), before, "{}", case.name);
        assert!(run.shim_calls().is_empty(), "{}", case.name);
    }
}

fn snapshot(run: &Run) -> Vec<String> {
    let mut entries = Vec::new();
    collect(&run.root(), &run.root(), &mut entries);
    entries.sort();
    entries
}

fn collect(root: &std::path::Path, directory: &std::path::Path, entries: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(directory) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let is_directory = fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir());
        if relative.starts_with("github-output") || relative.starts_with("shim.log") {
            continue;
        }
        entries.push(relative);
        if is_directory {
            collect(root, &path, entries);
        }
    }
}

#[test]
fn cli_an_empty_existing_candidate_directory_is_accepted_and_filled() {
    let world = World::taskrock();
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    add_recorded_taskrock_files(&mut routes);
    let server = start(routes);
    let run = Run::new(
        "empty",
        &document(TASKROCK_IDENTITY, &platforms("taskrock")),
    );
    fs::create_dir(&run.candidate).unwrap_or_else(|e| unreachable!("{e}"));
    let output = run.go_to_candidate(&server, &[]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
    assert!(exists(&run.candidate.join("Formula")));
}
