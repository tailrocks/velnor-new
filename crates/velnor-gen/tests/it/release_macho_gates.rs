// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use velnor_model::helper_gates::MACHO_HELPER;

use velnor_gen::{
    ConfigFile, GenerateError, check_config_keys, expected_files, key_gates, required_helper,
};
use velnor_model::{HelperVersion, RELEASE_CONFIG_PATH, RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::pipeline::view;
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::release_fixture::{APP, LOCK, release_view};
use crate::release_yml_binaries::runs;
use crate::yaml_tree::{Node, parse};

type TestResult = Result<(), Box<dyn Error>>;

const MACOS_ARM64_DIGEST: &str =
    "macos-arm64 = \"39431db3aeccf193088fa8845896c627e3da004f683d4d4699d3d697c808c607\"\n";

fn version(patch: u64) -> String {
    format!("0.1.{patch}")
}

fn below() -> String {
    version(MACHO_HELPER.patch() - 1)
}

fn at() -> String {
    version(MACHO_HELPER.patch())
}

fn pin(view: &mut RepoView, helper: &str) {
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
}

fn family(darwin: &str, helper: &str) -> Result<RepoView, Box<dyn Error>> {
    let config = format!(
        "family_tag = \"app-v{{{{ version }}}}\"\n[[binaries]]\npackage = \"app\"\nformat = \"raw\"\nsmoke = true\nplatforms = [\"linux-x64\", \"{darwin}\"]\noptional_platforms = [\"{darwin}\"]\n"
    );
    let mut repo = release_view(&[APP], Some(&config))?;
    repo.files.insert(
        RepoPath::new("release-plz.toml")?,
        b"[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npr_branch_prefix = \"release-plz-app-\"\ngit_only = true\n\n[[package]]\nname = \"app\"\nrelease = false\n".to_vec(),
    );
    pin(&mut repo, helper);
    Ok(repo)
}

fn refusal(repo: &RepoView) -> Option<GenerateError> {
    expected_files(repo).err()
}

#[test]
fn all_four_macos_key_gates_use_macho_helper() {
    let expected = [
        ("binaries.macos_deployment_target", None),
        ("binaries.macos_runner", None),
        ("binaries.optional_platforms", Some("macos-x64")),
        ("binaries.platforms", Some("macos-x64")),
    ];
    for (key, value) in expected {
        let rows: Vec<_> = key_gates()
            .filter(|row| row.file == ConfigFile::Release && row.key == key && row.value == value)
            .collect();
        assert_eq!(rows.len(), 1, "{key} {value:?}");
        assert_eq!(
            rows[0].gate.patch(),
            MACHO_HELPER.patch(),
            "{key} {value:?}"
        );
    }
}

#[test]
fn a_value_gate_matches_a_string_inside_a_terminal_array() -> TestResult {
    let config = |platforms: &str| {
        let mut repo = view(&["Cargo.toml"], None)?;
        repo.files.insert(
            RELEASE_CONFIG_PATH,
            format!("[[binaries]]\npackage = \"app\"\nplatforms = {platforms}\n").into_bytes(),
        );
        Ok::<_, Box<dyn Error>>(repo)
    };
    let intel = required_helper(&config("[\"linux-x64\", \"macos-x64\"]")?);
    assert_eq!(intel, Some(MACHO_HELPER.first()));
    for other in ["[\"linux-x64\", \"macos-arm64\"]", "[\"linux-x64\"]"] {
        assert_ne!(
            required_helper(&config(other)?),
            Some(MACHO_HELPER.first()),
            "{other}"
        );
    }
    Ok(())
}

#[test]
fn the_optional_platforms_gate_holds_without_a_platforms_declaration() -> TestResult {
    let mut repo = view(&["Cargo.toml"], None)?;
    repo.files.insert(
        RELEASE_CONFIG_PATH,
        b"[[binaries]]\npackage = \"app\"\noptional_platforms = [\"macos-x64\"]\n".to_vec(),
    );
    let refused = check_config_keys(&repo, &HelperVersion::new(below())?).err();
    assert!(
        matches!(&refused, Some(GenerateError::ConfigKeyHelperTooOld { key: "binaries.optional_platforms", value: Some("macos-x64"), first, .. }) if *first == MACHO_HELPER.first()),
        "{refused:?}"
    );
    assert!(check_config_keys(&repo, &HelperVersion::new(at())?).is_ok());
    Ok(())
}

#[test]
fn a_raw_family_with_a_darwin_target_is_refused_below_the_gate_and_generates_at_it() -> TestResult {
    let arm = family("macos-arm64", &below())?;
    assert!(check_config_keys(&arm, &HelperVersion::new(below())?).is_ok());
    let refused = refusal(&arm);
    assert!(
        matches!(&refused, Some(GenerateError::MachoHelperTooOld(found)) if found.to_string() == below()),
        "{refused:?}"
    );
    let intel = family("macos-x64", &below())?;
    let refused = check_config_keys(&intel, &HelperVersion::new(below())?).err();
    assert!(
        matches!(&refused, Some(GenerateError::ConfigKeyHelperTooOld { value: Some("macos-x64"), first, .. }) if *first == MACHO_HELPER.first()),
        "{refused:?}"
    );
    for darwin in ["macos-arm64", "macos-x64"] {
        let repo = family(darwin, &at())?;
        assert!(refusal(&repo).is_none(), "{darwin}: {:?}", refusal(&repo));
    }
    Ok(())
}

fn archive(helper: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = release_view(
        &[APP],
        Some("[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\n"),
    )?;
    pin(&mut repo, helper);
    Ok(repo)
}

#[test]
fn an_archive_with_a_macos_target_needs_the_macho_helper() -> TestResult {
    let refused = refusal(&archive(&below())?);
    assert!(
        matches!(&refused, Some(GenerateError::MachoHelperTooOld(_))),
        "{refused:?}"
    );
    assert_eq!(
        refused.map(|error| error.to_string()),
        Some(format!(
            "a macOS release build runs velnor-ci release check-macho, which velnor-ci {} lacks; pin a newer release with velnor-gen pin-helper",
            below()
        ))
    );
    assert!(refusal(&archive(&at())?).is_none());
    Ok(())
}

const NATIVE_RAW: &str = "[[binaries]]\npackage = \"app\"\nformat = \"raw\"\nplatforms = [\"macos-arm64\"]\nmacos_runner = true\n";

fn native_raw(private: bool, digest: bool) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = release_view(&[APP], Some(NATIVE_RAW))?;
    let helper = if private { "0.1.134".to_owned() } else { at() };
    let lock = LOCK.replace("0.1.81", &helper);
    let lock = if digest {
        lock
    } else {
        lock.replacen(MACOS_ARM64_DIGEST, "", 1)
    };
    repo.files.insert(LOCK_PATH, lock.into_bytes());
    let section = if private { HANDOFF_SECTION } else { "" };
    repo.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{section}").into_bytes(),
    );
    Ok(repo)
}

fn release_tree(repo: &RepoView) -> Result<Node, Box<dyn Error>> {
    let text = expected_files(repo)?
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    Ok(parse(&text)?)
}

fn installs(tree: &Node) -> Result<Vec<usize>, Box<dyn Error>> {
    let build = tree
        .at(&["jobs", "build-app-macos-arm64"])
        .ok_or("no build job")?;
    Ok(build
        .get("steps")
        .map_or(&[][..], Node::items)
        .iter()
        .enumerate()
        .filter(|(_, step)| {
            step.get("uses")
                .and_then(Node::text)
                .is_some_and(|uses| uses.contains("/setup-velnor@"))
        })
        .map(|(index, _)| index)
        .collect())
}

fn first_helper_command(tree: &Node) -> Result<usize, Box<dyn Error>> {
    tree.at(&["jobs", "build-app-macos-arm64"])
        .ok_or("no build job")?
        .get("steps")
        .map_or(&[][..], Node::items)
        .iter()
        .position(|step| {
            step.get("run")
                .and_then(Node::text)
                .is_some_and(|run| run.starts_with("velnor-ci "))
        })
        .ok_or_else(|| "no helper command".into())
}

#[test]
fn a_native_raw_job_installs_the_helper_once_before_its_mach_o_check() -> TestResult {
    let tree = release_tree(&native_raw(false, true)?)?;
    let at = installs(&tree)?;
    assert_eq!(at.len(), 1);
    assert!(at[0] < first_helper_command(&tree)?);
    let build = tree
        .at(&["jobs", "build-app-macos-arm64"])
        .ok_or("no build job")?;
    assert!(
        runs(build)
            .iter()
            .any(|run| run.starts_with("velnor-ci release check-macho "))
    );
    Ok(())
}

#[test]
fn a_native_job_needs_a_macos_arm64_digest_with_or_without_private_sources() -> TestResult {
    for private in [false, true] {
        let refused = refusal(&native_raw(private, false)?);
        assert!(
            matches!(refused, Some(GenerateError::MacosRunnerHelperMissing)),
            "private {private}: {refused:?}"
        );
    }
    let tree = release_tree(&native_raw(true, true)?)?;
    let at = installs(&tree)?;
    assert_eq!(at.len(), 1);
    assert!(at[0] < first_helper_command(&tree)?);
    Ok(())
}

#[test]
fn the_macos_keys_are_refused_one_patch_below_the_gate_and_accepted_at_it() -> TestResult {
    for config in [
        "[[binaries]]\npackage = \"app\"\nmacos_runner = true\n",
        "[[binaries]]\npackage = \"app\"\nmacos_deployment_target = \"12.0\"\n",
    ] {
        let mut repo = view(&["Cargo.toml"], None)?;
        repo.files
            .insert(RELEASE_CONFIG_PATH, config.as_bytes().to_vec());
        let refused = check_config_keys(&repo, &HelperVersion::new(below())?).err();
        assert!(
            matches!(&refused, Some(GenerateError::ConfigKeyHelperTooOld { first, .. }) if *first == MACHO_HELPER.first()),
            "{config}: {refused:?}"
        );
        assert!(
            check_config_keys(&repo, &HelperVersion::new(at())?).is_ok(),
            "{config}"
        );
    }
    Ok(())
}
