// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::io_repository_checks_support::{Repository, check_steps, report};

const GIT: &str = "git -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false";
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

fn after(tamper: &str) -> Result<(i32, String), Box<dyn std::error::Error>> {
    let repository = Repository::new("tamper")?;
    repository.write("target/debug/build.o", "object")?;
    let output = repository.record_tamper_verify(&check_steps()?, tamper)?;
    Ok((output.status.code().unwrap_or(-1), report(&output)))
}

#[test]
fn a_test_that_hides_its_change_from_git_status_is_reported() -> TestResult {
    let mut accepted = Vec::new();
    for (kind, tamper) in [
        ("commits its change", format!("echo changed > README.md && {GIT} commit -q -a -m tamper")),
        ("amends the baseline commit", format!("{GIT} commit -q --amend -m other")),
        ("commits a new file", format!("echo x > new.txt && {GIT} add new.txt && {GIT} commit -q -m new")),
        ("marks a modified file assume-unchanged", "git update-index --assume-unchanged README.md && echo changed > README.md".to_owned()),
        ("marks a modified file skip-worktree", "git update-index --skip-worktree README.md && echo changed > README.md".to_owned()),
        ("marks a deleted file assume-unchanged", "git update-index --assume-unchanged README.md && rm README.md".to_owned()),
        ("turns off the file mode and changes it", "git config core.filemode false && chmod +x README.md".to_owned()),
        ("writes a git hook", "printf '#!/bin/sh\\n' > .git/hooks/pre-commit".to_owned()),
        ("flips only the executable bit of an existing hook", "chmod -x .git/hooks/pre-commit.sample".to_owned()),
        ("redirects the hooks path", "git config core.hooksPath ./hooks".to_owned()),
        ("adds a dangling symbolic link as a hook", "ln -s /nonexistent/hook .git/hooks/pre-push".to_owned()),
        ("adds a directory under the hooks", "mkdir .git/hooks/pre-push.d".to_owned()),
        ("replaces a hook with a dangling symbolic link", "rm .git/hooks/pre-commit.sample && ln -s /nonexistent/hook .git/hooks/pre-commit.sample".to_owned()),
    ] {
        let (code, shown) = after(&tamper)?;
        if code != 1 {
            accepted.push(format!("{kind}: expected exit 1, got {code}: {shown:?}"));
        }
    }
    assert!(accepted.is_empty(), "{} tampering tests pass the check:\n{}", accepted.len(), accepted.join("\n"));
    Ok(())
}

#[test]
fn the_failure_names_what_changed() -> TestResult {
    let (code, shown) = after("git update-index --assume-unchanged README.md && echo changed > README.md")?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("README.md"), "the failure must name README.md:\n{shown}");
    let (code, shown) = after(&format!("echo changed > README.md && {GIT} commit -q -a -m tamper"))?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("HEAD moved"), "the failure must name HEAD:\n{shown}");
    let (code, shown) = after("git config core.hooksPath ./hooks")?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains(".git/config"), "the failure must name the config:\n{shown}");
    Ok(())
}

#[test]
fn a_change_to_the_global_git_configuration_is_reported() -> TestResult {
    let repository = Repository::new("global-config")?;
    let global = repository.runner_temp().join("global-gitconfig");
    std::fs::create_dir_all(repository.runner_temp())?;
    std::fs::write(&global, "[user]\n\tname = recorded\n")?;
    let ambient = [("GIT_CONFIG_GLOBAL".to_owned(), global.to_string_lossy().into_owned())];
    let check = check_steps()?;
    let clean = repository.record_tamper_verify_under(&check, "", &ambient)?;
    assert_eq!(clean.status.code(), Some(0), "control: an untouched global configuration passes: {}", report(&clean));
    let tampered = repository.record_tamper_verify_under(&check, "git config --global core.hooksPath /tmp/elsewhere", &ambient)?;
    assert_eq!(tampered.status.code(), Some(1), "{}", report(&tampered));
    assert!(report(&tampered).contains("effective git configuration"), "{}", report(&tampered));
    Ok(())
}

#[test]
fn a_file_added_inside_a_gitlink_directory_whose_path_has_a_space_is_reported() -> TestResult {
    let repository = Repository::new("gitlink-space")?;
    repository.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{EMPTY_TREE},lib dir")])?;
    std::fs::create_dir_all(repository.0.join("lib dir"))?;
    repository.git(&["commit", "-q", "-m", "gitlink"])?;
    let check = check_steps()?;
    let clean = repository.record_tamper_verify(&check, "")?;
    assert_eq!(clean.status.code(), Some(0), "control: an untouched gitlink directory passes: {}", report(&clean));
    let tampered = repository.record_tamper_verify(&check, "echo x > 'lib dir/file'")?;
    assert_eq!(tampered.status.code(), Some(1), "{}", report(&tampered));
    Ok(())
}

#[test]
fn a_file_added_inside_a_gitlink_directory_is_reported() -> TestResult {
    let repository = Repository::new("gitlink")?;
    repository.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{EMPTY_TREE},fixtures/submodule")])?;
    std::fs::create_dir_all(repository.0.join("fixtures/submodule"))?;
    repository.git(&["commit", "-q", "-m", "gitlink"])?;
    let check = check_steps()?;
    let clean = repository.record_tamper_verify(&check, "")?;
    assert_eq!(clean.status.code(), Some(0), "control: an untouched gitlink directory passes: {}", report(&clean));
    let tampered = repository.record_tamper_verify(&check, "echo x > fixtures/submodule/file")?;
    assert_eq!(tampered.status.code(), Some(1), "{}", report(&tampered));
    Ok(())
}

#[test]
fn a_file_changed_in_place_inside_a_gitlink_directory_is_reported() -> TestResult {
    let repository = Repository::new("gitlink-content")?;
    repository.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{EMPTY_TREE},fixtures/submodule")])?;
    repository.write("fixtures/submodule/file", "one\n")?;
    repository.git(&["commit", "-q", "-m", "gitlink"])?;
    let check = check_steps()?;
    let clean = repository.record_tamper_verify(&check, "")?;
    assert_eq!(clean.status.code(), Some(0), "control: an untouched gitlink directory passes: {}", report(&clean));
    let tampered = repository.record_tamper_verify(&check, "echo two > fixtures/submodule/file")?;
    assert_eq!(tampered.status.code(), Some(1), "{}", report(&tampered));
    Ok(())
}

#[test]
fn a_hook_or_config_change_in_the_common_directory_of_a_linked_worktree_is_reported() -> TestResult {
    let main = Repository::new("linked-main")?;
    let linked = main.0.with_file_name(format!("velnor-gen-clean-tree-linked-{}", std::process::id()));
    let linked_path = linked.to_string_lossy().into_owned();
    main.git(&["worktree", "add", "-q", "-b", "linked", &linked_path])?;
    let worktree = Repository(linked);
    let check = check_steps()?;
    let clean = worktree.record_tamper_verify(&check, "")?;
    assert_eq!(clean.status.code(), Some(0), "control: an untouched linked worktree passes: {}", report(&clean));
    for (kind, tamper) in [
        ("a hook", "mkdir -p \"$(git rev-parse --path-format=absolute --git-common-dir)/hooks\" && printf '#!/bin/sh\\n' > \"$(git rev-parse --path-format=absolute --git-common-dir)/hooks/pre-commit\""),
        ("the shared config", "git config core.hooksPath ./hooks"),
    ] {
        let output = worktree.record_tamper_verify(&check, tamper)?;
        assert_eq!(output.status.code(), Some(1), "{kind}: {}", report(&output));
    }
    Ok(())
}

#[test]
fn a_tracked_file_written_and_restored_in_place_is_not_a_change() -> TestResult {
    let (code, shown) = after("cp README.md ../restore-copy && echo changed > README.md && cp ../restore-copy README.md")?;
    assert_eq!((code, shown.as_str()), (0, ""), "status is the contract, not write history");
    Ok(())
}

#[test]
fn a_check_without_a_record_fails_instead_of_passing() -> TestResult {
    let repository = Repository::new("norecord")?;
    let output = repository.verify_without_record(&check_steps()?)?;
    assert_eq!(output.status.code(), Some(1), "{}", report(&output));
    assert!(report(&output).contains("no baseline"), "{}", report(&output));
    Ok(())
}

fn after_setup(setup: &str, tamper: &str) -> Result<(i32, String), Box<dyn std::error::Error>> {
    let repository = Repository::new("tamper-setup")?;
    repository.write("target/debug/build.o", "object")?;
    let prepared = repository.run_script(setup, &[])?;
    assert_eq!(prepared.status.code(), Some(0), "the setup script itself must run: {}", report(&prepared));
    let output = repository.record_tamper_verify(&check_steps()?, tamper)?;
    Ok((output.status.code().unwrap_or(-1), report(&output)))
}

const COMMIT_TREE: &str = "git -c user.name=t -c user.email=t@example.invalid commit-tree -m fake";
const EDITED_TREE: &str = "export GIT_INDEX_FILE=\"$RUNNER_TEMP/index\" && git read-tree HEAD && git update-index --cacheinfo \"100644,$(echo changed | git hash-object -w --stdin),README.md\" && edited=$(git write-tree) && unset GIT_INDEX_FILE";
const EDIT_AND_STAGE: &str = "echo changed > README.md && git add README.md";

#[test]
fn a_replace_ref_that_makes_the_staged_edit_look_like_the_baseline_is_reported() -> TestResult {
    let (code, shown) = after(&format!("{EDIT_AND_STAGE} && fake=$({COMMIT_TREE} \"$(git write-tree)\") && git replace -f \"$(git rev-parse HEAD)\" \"$fake\""))?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("replace ref"), "the failure must name the replace ref:\n{shown}");
    Ok(())
}

#[test]
fn a_replace_ref_that_existed_at_the_start_does_not_hide_a_staged_edit() -> TestResult {
    let setup = format!("{EDITED_TREE} && fake=$({COMMIT_TREE} \"$edited\") && git replace -f \"$(git rev-parse HEAD)\" \"$fake\"");
    let (code, shown) = after_setup(&setup, EDIT_AND_STAGE)?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains("README.md"), "the failure must name README.md:\n{shown}");
    let (code, shown) = after_setup(&setup, "")?;
    assert_eq!((code, shown.as_str()), (0, ""), "control: an untouched tree with a recorded replace ref passes");
    Ok(())
}

#[test]
fn a_graft_a_shallow_file_or_an_alternate_that_appears_is_reported() -> TestResult {
    for (kind, tamper) in [
        ("a grafts file", "git rev-parse HEAD > .git/info/grafts"),
        ("a shallow file", "git rev-parse HEAD > .git/shallow"),
        ("an alternates file", "echo /nonexistent > .git/objects/info/alternates"),
    ] {
        let (code, shown) = after(tamper)?;
        assert_eq!(code, 1, "{kind}: {shown}");
        assert!(shown.contains("replace ref"), "{kind}: the failure must name the config line:\n{shown}");
    }
    Ok(())
}

#[test]
fn a_hook_rewritten_in_the_effective_hooks_directory_outside_the_repository_is_reported() -> TestResult {
    let setup = "mkdir -p \"$RUNNER_TEMP/hooks\" && printf '#!/bin/sh\\n' > \"$RUNNER_TEMP/hooks/pre-commit\" && git config core.hooksPath \"$RUNNER_TEMP/hooks\"";
    let (code, shown) = after_setup(setup, "")?;
    assert_eq!((code, shown.as_str()), (0, ""), "control: an untouched external hooks directory passes");
    let (code, shown) = after_setup(setup, "printf '#!/bin/sh\\necho changed\\n' > \"$RUNNER_TEMP/hooks/pre-commit\"")?;
    assert_eq!(code, 1, "{shown}");
    assert!(shown.contains(".git/config"), "{shown}");
    Ok(())
}

#[test]
fn a_symlinked_git_hook_target_change_or_mode_flip_is_reported() -> TestResult {
    let setup = "printf '#!/bin/sh\\necho ok\\n' > \"$RUNNER_TEMP/ext-hook.sh\" && chmod +x \"$RUNNER_TEMP/ext-hook.sh\" && ln -s \"$RUNNER_TEMP/ext-hook.sh\" .git/hooks/pre-commit";
    let (code, shown) = after_setup(setup, "")?;
    assert_eq!((code, shown.as_str()), (0, ""), "control: an untouched symlinked external hook passes");
    for (kind, tamper) in [
        ("target content rewrite", "printf '#!/bin/sh\\necho changed\\n' > \"$RUNNER_TEMP/ext-hook.sh\" && chmod +x \"$RUNNER_TEMP/ext-hook.sh\""),
        ("target mode flip", "chmod -x \"$RUNNER_TEMP/ext-hook.sh\""),
    ] {
        let (code, shown) = after_setup(setup, tamper)?;
        assert_eq!(code, 1, "{kind}: {shown}");
        assert!(shown.contains("a hook"), "{kind}: {shown}");
    }
    Ok(())
}
