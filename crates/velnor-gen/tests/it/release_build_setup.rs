// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use velnor_gen::GenerateError;
use velnor_gen::io::{Error as IoError, Recording, SAMPLE_REPOSITORY, recording_of, write_sample};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_release::ReleaseError;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::golden::{check_sample, load, samples};
use crate::golden_modes::copy;
use crate::pipeline::pin_for_keys;
use crate::private_sources::SECTION;
use crate::release_family_fixture::family_view;
use crate::release_symlink::{Scratch, copy_tree, git, run};
use crate::release_fixture::{APP, LOCK, TOOLS, release_view, steps};
use crate::release_unguarded::expected_release;
use crate::release_yml_binaries::job;
use crate::yaml_tree::{Node, parse};

type TestResult = Result<(), Box<dyn Error>>;

const SETUP: &str = "Install build dependencies";
const SCRIPT: &str = "ci/native-libs.sh";
const GNU: &str = "[[binaries]]\npackage = \"app\"\ntarget = \"gnu\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\nbuild_setup = \"ci/native-libs.sh\"\n";

fn tracked(mut view: RepoView, script: &str) -> Result<RepoView, Box<dyn Error>> {
    view.tracked_paths.insert(RepoPath::new(script)?);
    Ok(view)
}

fn workflow(view: &RepoView) -> Result<Node, Box<dyn Error>> {
    let text = expected_release(view)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("release.yml was not rendered")?;
    Ok(parse(&text)?)
}

fn package_release(config: &str, script: &str) -> Result<Node, Box<dyn Error>> {
    workflow(&tracked(release_view(&[APP], Some(config))?, script)?)
}

fn family_release(config: &str) -> Result<Node, Box<dyn Error>> {
    let view = family_view("0.1.81", config, false)?;
    let mut view = tracked(view, SCRIPT)?;
    pin_for_keys(&mut view)?;
    workflow(&view)
}

fn named<'a>(job: &'a Node, name: &str) -> Vec<(usize, &'a Node)> {
    steps(job)
        .iter()
        .enumerate()
        .filter(|(_, step)| step.get("name").and_then(Node::text) == Some(name))
        .collect()
}

fn count(job: &Node, name: &str) -> usize {
    named(job, name).len()
}

fn run_of(step: &Node) -> &str {
    step.get("run").and_then(Node::text).unwrap_or_default()
}

fn assert_native_build(tree: &Node, platform: &str, runner: &str, triple: &str) -> TestResult {
    let id = format!("build-app-{platform}");
    let build_job = job(tree, &id)?;
    assert_eq!(
        build_job.get("runs-on").and_then(Node::text),
        Some(runner),
        "{id}"
    );
    let setup = named(build_job, SETUP);
    assert_eq!(setup.len(), 1, "{id}");
    let build = named(build_job, &format!("Build app for {platform}"));
    assert_eq!(build.len(), 1, "{id}");
    assert_eq!(setup[0].0 + 1, build[0].0, "{id}");
    assert_eq!(run_of(setup[0].1), "bash ci/native-libs.sh", "{id}");
    for key in ["working-directory", "env", "if"] {
        assert!(setup[0].1.get(key).is_none(), "{id}: {key}");
    }
    let command = run_of(build[0].1);
    assert!(command.starts_with("cargo build "), "{id}: {command}");
    assert!(
        command.contains(&format!("--target {triple} ")),
        "{id}: {command}"
    );
    assert!(!command.contains("zigbuild"), "{id}: {command}");
    Ok(())
}

fn assert_both_linux_jobs(tree: &Node) -> TestResult {
    assert_native_build(
        tree,
        "linux-x64",
        "ubuntu-24.04",
        "x86_64-unknown-linux-gnu",
    )?;
    assert_native_build(
        tree,
        "linux-arm64",
        "ubuntu-24.04-arm",
        "aarch64-unknown-linux-gnu",
    )
}

#[test]
fn a_package_release_runs_the_script_right_before_each_native_linux_build() -> TestResult {
    assert_both_linux_jobs(&package_release(GNU, SCRIPT)?)
}

#[test]
fn a_family_release_runs_the_script_right_before_each_native_linux_build() -> TestResult {
    let config = format!(
        "roots = [\".\", \"tools\"]\nfamily_tag = \"tools-v{{{{ version }}}}\"\n{GNU}"
    );
    assert_both_linux_jobs(&family_release(&config)?)
}

#[test]
fn a_macos_target_of_the_same_entry_builds_with_zigbuild_and_gets_no_script() -> TestResult {
    let config = "[[binaries]]\npackage = \"app\"\ntarget = \"gnu\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\nbuild_setup = \"ci/native-libs.sh\"\n";
    let tree = package_release(config, SCRIPT)?;
    assert_native_build(
        &tree,
        "linux-x64",
        "ubuntu-24.04",
        "x86_64-unknown-linux-gnu",
    )?;
    let macos = job(&tree, "build-app-macos-arm64")?;
    assert_eq!(macos.get("runs-on").and_then(Node::text), Some("ubuntu-24.04"));
    assert_eq!(count(macos, SETUP), 0);
    let build = named(macos, "Build app for macos-arm64");
    assert!(run_of(build[0].1).starts_with("cargo zigbuild "));
    Ok(())
}

#[test]
fn a_private_source_token_is_dropped_before_the_repository_script_runs() -> TestResult {
    let mut view = tracked(release_view(&[APP], Some(GNU))?, SCRIPT)?;
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{SECTION}").into_bytes(),
    );
    pin_for_keys(&mut view)?;
    let tree = workflow(&view)?;
    let build_job = job(&tree, "build-app-linux-x64")?;
    let fetch = named(build_job, "Fetch the dependencies, then drop the token");
    let setup = named(build_job, SETUP);
    let build = named(build_job, "Build app for linux-x64");
    assert_eq!((fetch.len(), setup.len(), build.len()), (1, 1, 1));
    assert!(fetch[0].0 < setup[0].0, "the token is alive");
    assert_eq!(setup[0].0 + 1, build[0].0);
    assert!(run_of(build[0].1).contains(" --locked --offline "));
    Ok(())
}

#[test]
fn the_key_is_refused_below_the_helper_release_that_parses_it_and_accepted_at_it() -> TestResult {
    let view = tracked(release_view(&[APP], Some(GNU))?, SCRIPT)?;
    for (version, accepted) in [("0.1.124", false), ("0.1.125", true)] {
        let mut pinned = view.clone();
        pinned
            .files
            .insert(LOCK_PATH, LOCK.replace("0.1.81", version).into_bytes());
        match (expected_release(&pinned), accepted) {
            (Ok(_), true) => {}
            (Err(GenerateError::ConfigKeyHelperTooOld { key, first, .. }), false) => {
                assert_eq!((key, first), ("binaries.build_setup", (0, 1, 125)));
            }
            (other, _) => return Err(format!("{version}: {:?}", other.err()).into()),
        }
    }
    Ok(())
}

fn assert_not_tracked(result: Result<impl Sized, GenerateError>, what: &str) -> TestResult {
    match result {
        Err(GenerateError::Release(ReleaseError::BuildSetupNotTracked { value, .. })) => {
            assert_eq!(value, SCRIPT, "{what}");
            Ok(())
        }
        other => Err(format!("{what}: {:?}", other.err()).into()),
    }
}

#[test]
fn a_script_that_cargo_discovered_but_git_does_not_track_is_refused() -> TestResult {
    let mut package = release_view(&[APP], Some(GNU))?;
    package
        .files
        .insert(RepoPath::new(SCRIPT)?, b"#!/usr/bin/env bash\n".to_vec());
    assert_not_tracked(expected_release(&package), "package release")?;
    let config = format!(
        "roots = [\".\", \"tools\"]\nfamily_tag = \"tools-v{{{{ version }}}}\"\n{GNU}"
    );
    let mut family = family_view("0.1.81", &config, false)?;
    pin_for_keys(&mut family)?;
    family
        .files
        .insert(RepoPath::new(SCRIPT)?, b"#!/usr/bin/env bash\n".to_vec());
    assert_not_tracked(expected_release(&family), "family release")?;
    family.tracked_paths.insert(RepoPath::new(SCRIPT)?);
    assert!(expected_release(&family).is_ok());
    Ok(())
}

#[test]
fn a_script_at_the_repository_root_runs_through_a_path_bash_does_not_search() -> TestResult {
    let config = GNU.replace(SCRIPT, "setup.sh");
    let tree = package_release(&config, "setup.sh")?;
    let build_job = job(&tree, "build-app-linux-x64")?;
    assert_eq!(run_of(named(build_job, SETUP)[0].1), "bash ./setup.sh");
    Ok(())
}

#[test]
fn only_the_entry_that_names_a_script_gets_the_step() -> TestResult {
    let config = format!(
        "roots = [\".\", \"tools\"]\n{GNU}[[binaries]]\npackage = \"tools\"\ntarget = \"gnu\"\nplatforms = [\"linux-x64\"]\n"
    );
    let view = tracked(release_view(&[APP, TOOLS], Some(&config))?, SCRIPT)?;
    let tree = workflow(&view)?;
    assert_both_linux_jobs(&tree)?;
    assert_eq!(count(job(&tree, "build-tools-linux-x64")?, SETUP), 0);
    Ok(())
}

const SAMPLE: &str = "release-bin-build-setup";

fn recorded(view: RepoView, sample: &Path) -> Result<Recording, Box<dyn Error>> {
    let metadata = BTreeMap::from([(
        RepoPath::new("Cargo.toml")?,
        fs::read(sample.join("cargo-metadata/Cargo.toml.json"))?,
    )]);
    Ok(recording_of(
        Path::new(SAMPLE_REPOSITORY),
        view,
        metadata,
        &mut Vec::new(),
    )?)
}

#[test]
fn a_recorded_setup_script_keeps_its_path_without_its_content_and_replays_to_the_same_files()
-> TestResult {
    let sample = samples().join(SAMPLE);
    let recording = recorded(load(&sample)?, &sample)?;
    let root = std::env::temp_dir().join(format!("velnor-gen-build-setup-{}", std::process::id()));
    if root.exists() {
        fs::remove_dir_all(&root)?;
    }
    fs::create_dir_all(&root)?;
    write_sample(&root, SAMPLE, &recording)?;
    let replay = root.join("generator/samples").join(SAMPLE);
    copy(&sample.join("expected"), &replay.join("expected"))?;
    let listed = fs::read_to_string(replay.join("manifests.txt"))?;
    let copied = replay.join("view").join(SCRIPT).exists();
    let mismatches = check_sample(&replay, false)?;
    fs::remove_dir_all(&root)?;
    assert!(listed.lines().any(|line| line == SCRIPT), "{listed}");
    assert!(!copied);
    assert!(mismatches.is_empty(), "{mismatches:?}");
    Ok(())
}

#[test]
fn recording_refuses_a_setup_script_that_is_a_symlink_or_a_submodule() -> TestResult {
    let sample = samples().join(SAMPLE);
    let script = RepoPath::new(SCRIPT)?;
    for submodule in [false, true] {
        let mut view = load(&sample)?;
        if submodule {
            view.gitlinks.insert(script.clone());
        } else {
            view.symlinks.insert(script.clone());
        }
        let error = recorded(view, &sample)
            .err()
            .ok_or("the record was written")?;
        assert!(
            matches!(
                error.downcast_ref::<IoError>(),
                Some(IoError::Generate(GenerateError::Release(
                    ReleaseError::BuildSetupNotTracked { .. }
                )))
            ),
            "{error}"
        );
    }
    Ok(())
}

fn ruleset_of(repo: &Path) -> Result<(Option<i32>, String), Box<dyn Error>> {
    let output = run(repo)?;
    Ok((
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

fn assert_refused(repo: &Path, what: &str) -> TestResult {
    let (code, stderr) = ruleset_of(repo)?;
    assert_eq!(code, Some(2), "{what}: {stderr}");
    assert!(stderr.contains("which is not a tracked regular file"), "{what}: {stderr}");
    Ok(())
}

#[test]
fn a_setup_script_that_git_does_not_stage_as_a_regular_file_is_refused_in_a_real_repository()
-> TestResult {
    let repo = Scratch(std::env::temp_dir().join(format!(
        "velnor-gen-build-setup-repo-{}",
        std::process::id()
    )));
    fs::remove_dir_all(&repo.0).ok();
    copy_tree(&samples().join(SAMPLE).join("view"), &repo.0)?;
    fs::remove_file(repo.0.join("Cargo.toml"))?;
    fs::remove_file(repo.0.join("Cargo.lock"))?;
    fs::create_dir_all(repo.0.join("ci"))?;
    let script = repo.0.join(SCRIPT);
    fs::write(&script, "#!/usr/bin/env bash\n")?;
    git(&repo.0, &["init", "--quiet"])?;
    git(&repo.0, &["add", "--all"])?;
    git(&repo.0, &["rm", "--quiet", "--cached", SCRIPT])?;
    assert_refused(&repo.0, "untracked")?;
    git(&repo.0, &["add", "--intent-to-add", SCRIPT])?;
    assert_refused(&repo.0, "intent to add")?;
    git(&repo.0, &["add", SCRIPT])?;
    let (code, stderr) = ruleset_of(&repo.0)?;
    assert_eq!(code, Some(0), "staged: {stderr}");
    git(&repo.0, &["rm", "--quiet", "--cached", "--force", SCRIPT])?;
    fs::remove_file(&script)?;
    symlink("../Cargo.toml", &script)?;
    git(&repo.0, &["add", SCRIPT])?;
    assert_refused(&repo.0, "symlink")?;
    git(&repo.0, &["rm", "--quiet", "--cached", "--force", SCRIPT])?;
    fs::remove_file(&script)?;
    git(
        &repo.0,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},{SCRIPT}", "1".repeat(40)),
        ],
    )?;
    assert_refused(&repo.0, "gitlink")?;
    Ok(())
}
