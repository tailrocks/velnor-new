// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoPath;
use velnor_rust::{DetectError, LintFault, Reason, load_task_files};

use crate::facts::{TestResult, path};
use crate::lint_task_view::{fault_is, task_view, with_mise};
use crate::pipeline::workflow;

#[test]
fn a_mise_task_named_by_a_tracked_file_path_is_accepted_and_an_untracked_path_is_refused()
-> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/lint.ts'\n";
    fault_is(
        &with_mise(config, "")?,
        |f| matches!(f, LintFault::TaskMissing(task) if task == "./scripts/lint.ts"),
    )?;
    let mut view = with_mise(config, "")?;
    view.tracked_paths.insert(path("scripts/lint.ts")?);
    view.executables.insert(path("scripts/lint.ts")?);
    workflow(&view)?;
    let mut elsewhere = with_mise(config, "")?;
    elsewhere.tracked_paths.insert(path("scripts/other.ts")?);
    fault_is(&elsewhere, |f| matches!(f, LintFault::TaskMissing(_)))?;
    let escaping = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/../scripts/lint.ts'\n";
    let mut view = with_mise(escaping, "")?;
    view.tracked_paths.insert(path("scripts/lint.ts")?);
    view.executables.insert(path("scripts/lint.ts")?);
    fault_is(&view, |f| matches!(f, LintFault::TaskMissing(_)))?;
    Ok(())
}

#[test]
fn an_explicit_task_path_that_is_a_symlink_or_a_gitlink_is_refused() -> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/lint.ts'\n";
    let target = path("scripts/lint.ts")?;
    let mut regular = with_mise(config, "")?;
    regular.tracked_paths.insert(target.clone());
    regular.executables.insert(target.clone());
    workflow(&regular)?;
    let mut symlink = with_mise(config, "")?;
    symlink.tracked_paths.insert(target.clone());
    symlink.executables.insert(target.clone());
    symlink.symlinks.insert(target.clone());
    fault_is(&symlink, |f| matches!(f, LintFault::TaskFileSymlink { .. }))?;
    let mut gitlink = with_mise(config, "")?;
    gitlink.tracked_paths.insert(target.clone());
    gitlink.executables.insert(target.clone());
    gitlink.gitlinks.insert(target);
    fault_is(&gitlink, |f| {
        matches!(f, LintFault::TaskFileSubmodule { .. })
    })?;
    Ok(())
}

#[test]
fn an_explicit_task_path_must_be_executable() -> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/lint.ts'\n";
    let target = path("scripts/lint.ts")?;
    let mut plain = with_mise(config, "")?;
    plain.tracked_paths.insert(target.clone());
    fault_is(&plain, |f| {
        matches!(f, LintFault::TaskFileNotExecutable { .. })
    })?;
    plain.executables.insert(target);
    workflow(&plain)?;
    Ok(())
}

#[test]
fn a_symlink_or_gitlink_in_a_task_folder_is_a_link_fault_for_a_name_and_a_file_fault_for_its_path()
-> TestResult {
    let target = path("mise-tasks/lint.ts")?;
    for task in ["lint", "lint.ts", "./mise-tasks/lint.ts"] {
        let explicit = task.starts_with("./");
        let config = format!("[[lint]]\nkind = 'mise-task'\ntask = '{task}'\n");
        let mut regular = with_mise(&config, "")?;
        regular.tracked_paths.insert(target.clone());
        regular.executables.insert(target.clone());
        workflow(&regular)?;
        let mut symlink = regular.clone();
        symlink.symlinks.insert(target.clone());
        fault_is(&symlink, |f| match f {
            LintFault::TaskFileSymlink { task: found, .. } => explicit && found == task,
            LintFault::TaskFolderLink {
                task: found,
                path: linked,
                kind: "symlink",
            } => !explicit && found == task && linked == "mise-tasks/lint.ts",
            _ => false,
        })?;
        let mut gitlink = regular.clone();
        gitlink.gitlinks.insert(target.clone());
        fault_is(&gitlink, |f| match f {
            LintFault::TaskFileSubmodule { task: found, .. } => explicit && found == task,
            LintFault::TaskFolderLink {
                task: found,
                path: linked,
                kind: "submodule",
            } => !explicit && found == task && linked == "mise-tasks/lint.ts",
            _ => false,
        })?;
    }
    Ok(())
}

#[test]
fn a_task_folder_file_that_is_not_executable_is_skipped_by_mise_and_so_provides_nothing()
-> TestResult {
    for (task, files) in [
        ("lint", vec![("mise-tasks/lint.ts", false)]),
        ("lint.ts", vec![("mise-tasks/lint.ts", false)]),
    ] {
        let view = task_view(task, &files)?;
        fault_is(
            &view,
            |f| matches!(f, LintFault::TaskMissing(found) if found == task),
        )?;
    }
    workflow(&task_view(
        "lint",
        &[("mise-tasks/lint.sh", true), ("mise-tasks/lint.ts", false)],
    )?)?;
    workflow(&task_view("check", &[("mise-tasks/check", false)])?)?;
    Ok(())
}

#[test]
fn a_task_file_below_a_gitlink_is_refused_whatever_the_view_lists() -> TestResult {
    let mut view = task_view(
        "./vendor/sub/scripts/lint.ts",
        &[("vendor/sub/scripts/lint.ts", true)],
    )?;
    workflow(&view)?;
    view.gitlinks.insert(path("vendor/sub")?);
    fault_is(&view, |f| matches!(f, LintFault::TaskFileSubmodule { .. }))?;
    let mut folder = task_view("lint", &[("vendor/sub/mise-tasks/lint.ts", true)])?;
    folder.gitlinks.insert(path("vendor/sub")?);
    fault_is(
        &folder,
        |f| matches!(f, LintFault::TaskMissing(task) if task == "lint"),
    )?;
    Ok(())
}

#[test]
fn a_mise_header_that_adds_a_dependency_a_tool_or_a_template_to_a_task_file_is_refused()
-> TestResult {
    for (header, key) in [
        ("#MISE depends=[\"gen\"]", "depends"),
        ("// [MISE] tools={ jq = \"1.8\" }", "tools"),
        ("# [MISE] depends_post=[\"gen\"]", "depends"),
        ("#[MISE] extends=\"base\"", "extends"),
        (
            "#MISE description=\"x\"\n#MISE depends = [\n#MISE \"gen\"\n#MISE ]",
            "depends",
        ),
        ("-- MISE depends=[\"gen\"]", "depends"),
        ("--MISE tools={ jq = \"1.8\" }", "tools"),
        (":: [MISE] extends=\"base\"", "extends"),
        ("::MISE depends=[\"gen\"]", "depends"),
        ("#MISE\tdepends=[\"gen\"]", "depends"),
        ("#MISE \"dep\\u0065nds\"=[\"gen\"]", "a backslash escape"),
        ("#MISE description=\"a\\tb\"", "a backslash escape"),
    ] {
        for (task, file) in [
            ("./scripts/lint.ts", "scripts/lint.ts"),
            ("lint", "mise-tasks/lint"),
        ] {
            let mut view = task_view(task, &[(file, true)])?;
            view.files.insert(
                path(file)?,
                format!("#!/bin/sh\n{header}\ntrue\n").into_bytes(),
            );
            fault_is(&view, |f| {
                matches!(f, LintFault::TaskFileHeader { key: found, path: at, .. }
                    if *found == key && at == file)
            })
            .map_err(|error| format!("{header:?} in {file}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn a_task_file_whose_header_sets_nothing_mise_follows_is_accepted() -> TestResult {
    for body in [
        "#!/bin/sh\n#MISE description=\"lint the docs\"\n#MISE env = { A = \"1\" }\ntrue\n",
        "#!/bin/sh\n# mise depends=[\"gen\"]\ntrue\n",
        "#!/bin/sh\n# the tools and depends of this script are plain words\ntrue\n",
        "#!/bin/sh\necho done #MISE depends=[\"gen\"]\n",
    ] {
        for (task, file) in [
            ("./scripts/lint.ts", "scripts/lint.ts"),
            ("lint", "mise-tasks/lint"),
        ] {
            let mut view = task_view(task, &[(file, true)])?;
            view.files.insert(path(file)?, body.as_bytes().to_vec());
            workflow(&view).map_err(|error| format!("{body:?} in {file}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn a_header_after_a_byte_order_mark_or_with_windows_line_endings_is_refused() -> TestResult {
    for body in [
        "\u{feff}#MISE depends=[\"gen\"]\ntrue\n",
        "#!/bin/sh\r\n#MISE depends=[\"gen\"]\r\ntrue\r\n",
        "\u{feff}#!/bin/sh\r\n// MISE tools={ jq = \"1.8\" }\r\n",
    ] {
        for (task, file) in [
            ("./scripts/lint.ts", "scripts/lint.ts"),
            ("lint", "mise-tasks/lint"),
        ] {
            let mut view = task_view(task, &[(file, true)])?;
            view.files.insert(path(file)?, body.as_bytes().to_vec());
            fault_is(&view, |f| matches!(f, LintFault::TaskFileHeader { .. }))
                .map_err(|error| format!("{body:?} in {file}: {error}"))?;
        }
    }
    Ok(())
}

#[test]
fn a_task_file_a_reader_cannot_load_is_refused_and_a_loaded_one_is_checked() -> TestResult {
    let unreadable = |_: &RepoPath| Ok::<Option<Vec<u8>>, DetectError>(None);
    for (task, file) in [
        ("./scripts/lint.ts", "scripts/lint.ts"),
        ("lint", "mise-tasks/lint"),
    ] {
        let mut view = task_view(task, &[(file, true)])?;
        let error = load_task_files(&mut view, unreadable, |error| error)
            .err()
            .ok_or("an unreadable task file was accepted")?;
        assert!(
            matches!(
                error,
                DetectError::Invalid { reason: Reason::Lint(LintFault::TaskFileUnread(ref at)), .. }
                    if at == file
            ),
            "{error:?}"
        );
        let mut plain = task_view(task, &[(file, true)])?;
        load_task_files(
            &mut plain,
            |_| Ok::<_, DetectError>(Some(b"true\n".to_vec())),
            |e| e,
        )?;
        workflow(&plain)?;
        let mut headed = task_view(task, &[(file, true)])?;
        load_task_files(
            &mut headed,
            |_| Ok::<_, DetectError>(Some(b"#MISE depends=[\"gen\"]\n".to_vec())),
            |e| e,
        )?;
        fault_is(&headed, |f| matches!(f, LintFault::TaskFileHeader { .. }))?;
    }
    let mut elsewhere = task_view("check", &[("scripts/other.ts", true)])?;
    load_task_files(&mut elsewhere, unreadable, |error| error)?;
    Ok(())
}
