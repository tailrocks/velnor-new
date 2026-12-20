// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use velnor_model::helper_gates::TAP_HELPER;

use velnor_gen::{Drift, GenerateError, expected_files, expected_over, plan_generate};
use velnor_model::{
    HOMEBREW_CHECK_WORKFLOW_PATH, HOMEBREW_CONFIG_PATH, HOMEBREW_WORKFLOW_PATH, Owner, RepoPath,
    RepoView, owner_of, seal,
};
use velnor_release::{HomebrewError, parse_config};
use velnor_rust::LOCK_PATH;

use crate::golden::{load, samples};
use crate::step_refs::{Callees, dangling_refs};
use crate::yaml_tree::document;

mod cask;
mod checks;
mod formula_check;
mod preview;
mod wiring;

type TestResult = Result<(), Box<dyn Error>>;

const SAMPLES: [(&str, &str); 3] = [
    ("homebrew-tap", "0.1.132"),
    ("homebrew-tap-multi", "0.1.132"),
    ("homebrew-tap-preview", "0.1.132"),
];
const WORKFLOW_PATHS: [RepoPath; 2] = [HOMEBREW_WORKFLOW_PATH, HOMEBREW_CHECK_WORKFLOW_PATH];

fn tap() -> Result<RepoView, Box<dyn Error>> {
    load(&samples().join("homebrew-tap"))
}

fn render_sample(name: &str) -> Result<(String, serde_json::Value), Box<dyn Error>> {
    let view = load(&samples().join(name))?;
    let text = update_workflow(&view)?;
    let doc = document(&text)?;
    Ok((text, doc))
}

fn render_check_sample(name: &str) -> Result<(String, serde_json::Value), Box<dyn Error>> {
    let view = load(&samples().join(name))?;
    let text = check_workflow(&view)?;
    let doc = document(&text)?;
    Ok((text, doc))
}

fn relock(view: &mut RepoView, patch: u64) -> TestResult {
    let lock = String::from_utf8(
        view.files
            .remove(&LOCK_PATH)
            .ok_or("the sample has no lock")?,
    )?;
    let (_, rest) = lock.split_once('\n').ok_or("the lock is one line")?;
    view.files.insert(
        LOCK_PATH,
        format!("version = \"0.1.{patch}\"\n{rest}").into_bytes(),
    );
    Ok(())
}

fn workflow_file(view: &RepoView, path: &RepoPath) -> Result<String, Box<dyn Error>> {
    expected_files(view)?
        .remove(path)
        .ok_or_else(|| format!("{path} was not generated").into())
}

fn update_workflow(view: &RepoView) -> Result<String, Box<dyn Error>> {
    workflow_file(view, &HOMEBREW_WORKFLOW_PATH)
}

fn check_workflow(view: &RepoView) -> Result<String, Box<dyn Error>> {
    workflow_file(view, &HOMEBREW_CHECK_WORKFLOW_PATH)
}

fn taken(path: &RepoPath) -> GenerateError {
    GenerateError::Homebrew(HomebrewError::WorkflowTaken {
        path: path.to_string(),
    })
}

fn on_disk(path: &RepoPath, bytes: &[u8]) -> BTreeMap<RepoPath, Vec<u8>> {
    BTreeMap::from([(path.clone(), bytes.to_vec())])
}

#[test]
fn a_tap_gets_the_update_workflow_sealed_by_velnor_gen() -> TestResult {
    let files = expected_files(&tap()?)?;
    for path in WORKFLOW_PATHS {
        let text = files.get(&path).ok_or("missing workflow")?;
        assert_eq!(owner_of(text.as_bytes()), Owner::VelnorGen, "{path}");
    }
    Ok(())
}

#[test]
fn a_repository_without_the_config_gets_no_update_workflow() -> TestResult {
    let mut view = tap()?;
    view.files.remove(&HOMEBREW_CONFIG_PATH);
    view.tracked_paths.remove(&HOMEBREW_CONFIG_PATH);
    let files = expected_files(&view)?;
    for path in WORKFLOW_PATHS {
        assert!(!files.contains_key(&path), "{path}");
    }
    Ok(())
}

#[test]
fn a_tap_without_a_helper_pin_is_refused() -> TestResult {
    let mut view = tap()?;
    view.files.remove(&LOCK_PATH);
    view.tracked_paths.remove(&LOCK_PATH);
    assert_eq!(
        expected_files(&view).err(),
        Some(GenerateError::HelperNotPinned)
    );
    Ok(())
}

#[test]
fn a_helper_one_release_below_the_floor_is_refused() -> TestResult {
    let mut view = tap()?;
    relock(&mut view, TAP_HELPER.patch() - 1)?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::HomebrewHelperTooOld(_))
    ));
    Ok(())
}

#[test]
fn a_helper_at_the_floor_renders_the_update_workflow() -> TestResult {
    let mut view = tap()?;
    relock(&mut view, TAP_HELPER.patch())?;
    let files = expected_files(&view)?;
    for path in WORKFLOW_PATHS {
        assert!(files.contains_key(&path), "{path}");
    }
    Ok(())
}

#[test]
fn a_config_the_parser_refuses_fails_generation_with_the_parser_error() -> TestResult {
    let mut view = tap()?;
    let config = String::from_utf8(
        view.files
            .remove(&HOMEBREW_CONFIG_PATH)
            .ok_or("the sample has no config")?,
    )?;
    view.files.insert(
        HOMEBREW_CONFIG_PATH,
        config.replace("schema = 1", "schema = 2").into_bytes(),
    );
    assert_eq!(
        expected_files(&view).err(),
        Some(GenerateError::Homebrew(HomebrewError::WrongSchema {
            found: 2
        }))
    );
    Ok(())
}

#[test]
fn a_tracked_config_missing_from_the_checkout_fails_generation() -> TestResult {
    let mut view = tap()?;
    view.files.remove(&HOMEBREW_CONFIG_PATH);
    assert_eq!(
        expected_files(&view).err(),
        Some(GenerateError::Homebrew(HomebrewError::MissingTrackedConfig))
    );
    Ok(())
}

#[test]
fn the_taps_own_workflow_regenerates_whatever_its_line_ends() -> TestResult {
    let view = tap()?;
    let expected = expected_files(&view)?;
    for path in WORKFLOW_PATHS {
        let text = expected.get(&path).ok_or("missing workflow")?;
        let crlf = text.replace('\n', "\r\n");
        for committed in [text.as_bytes(), crlf.as_bytes()] {
            let (files, _) = expected_over(&view, &on_disk(&path, committed))?;
            assert_eq!(files.get(&path), Some(text), "{path}");
        }
    }
    Ok(())
}

#[test]
fn a_workflow_sealed_under_another_header_is_refused_as_taken() -> TestResult {
    let foreign = seal(
        "# Generated by velnor-gen. Change something else and run `velnor-gen generate`.\n",
        "name: Other\n",
    );
    let view = tap()?;
    for path in WORKFLOW_PATHS {
        assert_eq!(
            expected_over(&view, &on_disk(&path, foreign.as_bytes())).err(),
            Some(taken(&path)),
            "{path}"
        );
    }
    Ok(())
}

#[test]
fn a_hand_written_or_badly_sealed_workflow_is_left_to_the_drift_guard() -> TestResult {
    let view = tap()?;
    let forged = format!(
        "# Generated by velnor-gen. Forged.\n# velnor-gen-sha256: {}\nname: Other\n",
        "0".repeat(64)
    );
    for path in WORKFLOW_PATHS {
        for committed in ["name: mine\n", forged.as_str()] {
            let files = on_disk(&path, committed.as_bytes());
            assert!(expected_over(&view, &files).is_ok(), "{path}");
            let (_, drifts) = plan_generate(&view, &files, false, &mut Vec::new())?;
            assert!(
                drifts.contains(&Drift::Foreign(path.clone())),
                "{path}: {committed}"
            );
        }
    }
    Ok(())
}

#[test]
fn only_propose_holds_the_write_token() -> TestResult {
    for (sample, version) in SAMPLES {
        let (text, doc) = render_sample(sample)?;
        assert!(!text.contains("tailrocks/homebrew"), "{sample}");
        checks::assert_permissions_and_environments(&doc)?;
        checks::assert_exact_steps(&doc, version)?;
        checks::assert_token_and_secret_placement(&doc)?;
    }
    Ok(())
}

#[test]
fn update_and_propose_wire_the_candidate_artifact_under_queue_concurrency() -> TestResult {
    for (sample, _) in SAMPLES {
        let (_, doc) = render_sample(sample)?;
        let (refs, dangling) = dangling_refs(&doc, &Callees::new());
        assert!(refs > 0 && dangling.is_empty(), "{sample}: {dangling:#?}");
        wiring::assert_concurrency_and_expressions(&doc)?;
        wiring::assert_artifact_handoff_and_steps(&doc)?;
    }
    Ok(())
}

#[test]
fn keep_alive_runs_only_on_schedule_and_skips_manually_disabled_workflows() -> TestResult {
    for (sample, _) in SAMPLES {
        let (_, doc) = render_sample(sample)?;
        wiring::assert_keep_alive(&doc)?;
    }
    Ok(())
}

#[test]
fn formula_check_matches_contract_for_both_samples() -> TestResult {
    let cases = [
        ("homebrew-tap", &[("widget", &[][..])][..], false),
        (
            "homebrew-tap-multi",
            &[
                ("widget", &[][..]),
                ("gadget", &[][..]),
                ("widget-2", &[][..]),
            ][..],
            true,
        ),
        (
            "homebrew-tap-preview",
            &[
                ("widget", &["widget-preview"][..]),
                ("widget-preview", &["widget"][..]),
            ][..],
            false,
        ),
    ];
    for (sample, formulas, expect_apt) in cases {
        let (text, doc) = render_check_sample(sample)?;
        let (refs, dangling) = dangling_refs(&doc, &Callees::new());
        assert!(refs > 0 && dangling.is_empty(), "{sample}: {dangling:#?}");
        formula_check::assert_sample_check(&text, &doc, formulas, expect_apt)?;
    }
    let multi = load(&samples().join("homebrew-tap-multi"))?;
    let config_text = std::str::from_utf8(&multi.files[&HOMEBREW_CONFIG_PATH])?;
    let parsed = parse_config(config_text)?;
    let packages: Vec<(&str, &[String])> = parsed
        .formulas
        .iter()
        .map(|formula| (formula.name.as_str(), formula.linux_packages.as_slice()))
        .collect();
    assert_eq!(
        packages,
        [
            ("widget", &[][..]),
            ("gadget", &["libsecret-1-0".to_owned()][..]),
            ("widget-2", &[][..]),
        ]
    );
    Ok(())
}

#[test]
fn trust_comes_before_every_brew_gate() -> TestResult {
    for (sample, formulas) in [
        ("homebrew-tap", &[("widget", &[][..])][..]),
        (
            "homebrew-tap-multi",
            &[
                ("widget", &[][..]),
                ("gadget", &[][..]),
                ("widget-2", &[][..]),
            ][..],
        ),
        (
            "homebrew-tap-preview",
            &[
                ("widget", &["widget-preview"][..]),
                ("widget-preview", &["widget"][..]),
            ][..],
        ),
    ] {
        let (_, doc) = render_check_sample(sample)?;
        formula_check::assert_trust_order(&doc, formulas)?;
    }
    Ok(())
}

#[test]
fn widget_2_uses_bracket_output_for_all_six_gates() -> TestResult {
    let (_, doc) = render_check_sample("homebrew-tap-multi")?;
    formula_check::assert_bracket_gates(&doc, "widget-2")?;
    formula_check::assert_partial_change_conditions(&doc)
}

#[test]
fn the_detection_command_catches_a_dated_arm64_row() -> TestResult {
    let (_, doc) = render_check_sample("homebrew-tap")?;
    formula_check::assert_detection_step_contract(&doc)
}

#[test]
fn a_formula_named_tap_keeps_both_outputs() -> TestResult {
    let mut view = tap()?;
    let raw = String::from_utf8(view.files[&HOMEBREW_CONFIG_PATH].clone())?;
    let updated = raw.replace("name = \"widget\"", "name = \"tap\"\nbin = \"widget\"");
    view.files
        .insert(HOMEBREW_CONFIG_PATH, updated.into_bytes());
    let text = check_workflow(&view)?;
    formula_check::assert_tap_named_formula(&text, &document(&text)?)
}

#[test]
fn long_gated_list_and_mixed_case_repository_stay_valid() -> TestResult {
    let mut view = tap()?;
    let mut config = String::from("schema = 1\nbot_app = \"acme-tap-bot\"\n");
    let mut expected_names = Vec::new();
    for index in 0..32 {
        let name = format!("f{index:02}-{}", "a".repeat(60));
        assert_eq!(name.len(), 64);
        let _ = write!(
            config,
            "\n[[formula]]\nname = \"{name}\"\nsource = \"Acme/Widget-Tool\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\nbin = \"widget\"\n\n[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n"
        );
        expected_names.push(name);
    }
    view.files.insert(HOMEBREW_CONFIG_PATH, config.into_bytes());
    let text = check_workflow(&view)?;
    checks::assert_long_gated_and_mixed_case(&text, &document(&text)?, &expected_names)
}
