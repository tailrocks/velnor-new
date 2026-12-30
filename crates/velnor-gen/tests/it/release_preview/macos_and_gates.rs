// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{
    ConfigFile, GenerateError, check_config_keys, expected_files, key_gates,
};
use velnor_model::helper_gates::PREVIEW_HELPER;
use velnor_model::{
    CommitSha, HelperRelease, HelperVersion, LintSyntax, PREVIEW_WORKFLOW_PATH, Platform,
    RELEASE_WORKFLOW_PATH, RepoPath, Sha256, Target, TargetKind, TargetName, WORKFLOWS_CONFIG_PATH,
};
use velnor_release::{ReleaseFiles, ReleasePlan};
use velnor_render::render_release;
use velnor_rust::LOCK_PATH;
use velnor_test_support::gh_expr::{Value as ExprValue, evaluate};

use super::{BASE_TOML, TestResult, pin_helper, preview_files, read_text, view_with};
use crate::release_fixture::RELEASE_HELPER_FLOOR;
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_helpers::command_layer_only;
use crate::release_fixture::{APP, TOOLS};
use crate::yaml_tree::document;

const MACOS_ARM64_DIGEST: &str =
    "macos-arm64 = \"39431db3aeccf193088fa8845896c627e3da004f683d4d4699d3d697c808c607\"\n";
const SCRIPT: &str = "ci/native-libs.sh";

#[test]
fn macos_extra_bins_and_runner_modes_follow_build_steps_without_check_tag() -> TestResult {
    for native in [false, true] {
        let toml = format!(
            "family_tag = \"tools-v{{{{ version }}}}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\", \"macos-x64\"]\ntarget = \"gnu\"\nbuild_setup = \"{SCRIPT}\"\nmacos_runner = {native}\nbins = [{{ bin = \"helper-bin\" }}]\n[preview]\n"
        );
        let mut repo = view_with(&[APP], &toml)?;
        repo.tracked_paths.insert(RepoPath::new(SCRIPT)?);
        repo.rust_metadata
            .get_mut(&RepoPath::new("Cargo.toml")?)
            .ok_or("no root metadata")?
            .members[0]
            .targets
            .push(Target {
                name: TargetName::new("helper-bin")?,
                kinds: vec![TargetKind::Bin],
                tests: false,
                doctest: false,
                source: None,
                requires_features: false,
                required_features: Vec::new(),
            });
        let lock = String::from_utf8(repo.files.get(&LOCK_PATH).cloned().unwrap_or_default())?;
        if !lock.contains("macos-arm64 = ") {
            repo.files.insert(
                LOCK_PATH,
                format!("{lock}{MACOS_ARM64_DIGEST}").into_bytes(),
            );
        }
        let (text, json, _) = preview_files(&repo)?;
        let jobs = json["jobs"].as_object().ok_or("no jobs")?;
        assert!(!jobs.contains_key("check-preview-macos"));
        for platform in ["macos-arm64", "macos-x64"] {
            let id = format!("build-app-{platform}");
            let steps = jobs[&id]["steps"].as_array().ok_or("no steps")?;
            let names: Vec<&str> = steps
                .iter()
                .filter_map(|s| s["name"].as_str())
                .collect();
            for bin in ["app", "helper-bin"] {
                let wanted = format!("Check the Mach-O of {bin}");
                assert_eq!(names.iter().filter(|n| **n == wanted).count(), 1, "{id} {wanted}");
            }
            assert!(!names.contains(&"Extract"), "{id}");
            assert!(!names.contains(&"Install build dependencies"), "{id}");
            for step in steps {
                let run = step["run"].as_str().unwrap_or_default();
                assert!(!run.contains("check-tag"), "{id}: {run}");
            }
            let version_run = steps.iter().find(|s| {
                s["run"]
                    .as_str()
                    .is_some_and(|r| r.ends_with("/app --version"))
            });
            if native && platform == "macos-arm64" {
                let step = version_run.ok_or("missing native --version check")?;
                let cond = step["if"].as_str().ok_or("missing --version if")?;
                assert_eq!(cond, "${{ steps.macho.outputs.host_runnable == 'true' }}");
                for (val, want) in [("true", true), ("false", false)] {
                    let evaluated = evaluate(cond, &|name| match name {
                        "steps.macho.outputs.host_runnable" => Ok(ExprValue::Str(val.to_owned())),
                        other => Err(format!("unexpected variable {other}")),
                    })?;
                    assert_eq!(evaluated, ExprValue::Bool(want), "{val}");
                }
            } else {
                assert!(version_run.is_none(), "{id}: unexpected --version step");
            }
        }
        let linux_steps = jobs["build-app-linux-x64"]["steps"]
            .as_array()
            .ok_or("no linux steps")?;
        assert!(
            linux_steps
                .iter()
                .any(|s| s["name"] == "Install build dependencies")
        );
        command_layer_only(|| -> TestResult {
            assert_eq!(violations(&text)?, Vec::<String>::new());
            assert_eq!(secret_job_violations(&text)?, Vec::<String>::new());
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn multi_root_family_renders_multiple_metadata_steps() -> TestResult {
    let toml = "roots = [\".\", \"tools\"]\nfamily_tag = \"tools-v{{ version }}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n[[binaries]]\npackage = \"tools\"\nplatforms = [\"linux-x64\"]\n[preview]\n";
    let repo = view_with(&[APP, TOOLS], toml)?;
    let helper = HelperRelease::new(
        HelperVersion::new(format!("0.1.{}", PREVIEW_HELPER.patch()))?,
        CommitSha::new("a".repeat(40))?,
        Platform::ALL
            .into_iter()
            .map(|p| Ok((p, Sha256::new("a".repeat(64))?)))
            .collect::<Result<_, Box<dyn std::error::Error>>>()?,
    )?;
    let files = ReleaseFiles {
        runners: velnor_rust::release_runners_for(&helper),
        release_toml: Some(toml.to_owned()),
        release_plz_toml: [
            (".".to_owned(), read_text(&repo, "release-plz.toml")?),
            ("tools".to_owned(), read_text(&repo, "tools/release-plz.toml")?),
        ]
        .into(),
        mise_tomls: vec![read_text(&repo, "mise.toml")?],
        mise_lock: read_text(&repo, "mise.lock")?,
        ..ReleaseFiles::default()
    };
    let plan = ReleasePlan::read(&files)?;
    let tools = plan.build_tools(&velnor_rust::tool_pins(&repo.files)?, &files.mise_lock)?;
    let rendered = render_release(
        &plan,
        &helper,
        "main",
        None,
        tools.as_ref(),
        LintSyntax::Jactionlint,
    )
    .map_err(GenerateError::Rules)?;
    let json = document(
        rendered
            .get(&PREVIEW_WORKFLOW_PATH)
            .ok_or("no preview.yml")?,
    )?;
    let steps = json["jobs"]["preview-version"]["steps"]
        .as_array()
        .ok_or("no steps")?;
    for (root, file) in [
        (".", "family-versions/family-0.json"),
        ("tools", "family-versions/family-1.json"),
    ] {
        let wanted = format!("Read the versions of the binaries of {root}");
        let step = steps
            .iter()
            .find(|s| s["name"] == wanted)
            .ok_or("missing metadata step")?;
        assert_eq!(step["if"], "${{ steps.status.outputs.state == 'open' }}");
        assert!(
            step["run"]
                .as_str()
                .is_some_and(|r| r.contains(file))
        );
    }
    let version = steps
        .iter()
        .find(|s| s["id"] == "version")
        .ok_or("missing version step")?;
    let run = version["run"].as_str().unwrap_or_default();
    assert!(run.contains("--package=app --package=tools family-versions/family-0.json family-versions/family-1.json"));
    Ok(())
}

#[test]
fn preview_key_gates_occupied_path_and_absent_table() -> TestResult {
    for key in ["preview", "preview.keep"] {
        let rows: Vec<_> = key_gates()
            .filter(|row| row.file == ConfigFile::Release && row.key == key)
            .collect();
        assert_eq!(rows.len(), 1, "{key}");
        assert_eq!(
            (rows[0].gate.patch(), rows[0].gate.commit()),
            (PREVIEW_HELPER.patch(), PREVIEW_HELPER.commit()),
            "{key}"
        );
    }
    let below = format!("0.1.{}", PREVIEW_HELPER.patch() - 1);
    let at = RELEASE_HELPER_FLOOR.to_owned();
    for body in [BASE_TOML.to_owned(), format!("{BASE_TOML}keep = 5\n")] {
        let mut repo = view_with(&[APP], &body)?;
        pin_helper(&mut repo, &below);
        assert!(matches!(
            check_config_keys(&repo, &HelperVersion::new(&below)?),
            Err(GenerateError::ConfigKeyHelperTooOld { key: "preview", first, .. }) if first == PREVIEW_HELPER.first()
        ));
        assert!(matches!(
            expected_files(&repo),
            Err(GenerateError::ConfigKeyHelperTooOld { key: "preview", first, .. }) if first == PREVIEW_HELPER.first()
        ));
        repo.files.remove(&LOCK_PATH);
        assert!(matches!(
            expected_files(&repo),
            Err(GenerateError::HelperNotPinned)
        ));
        pin_helper(&mut repo, &at);
        assert!(expected_files(&repo).is_ok());
    }
    let custom_toml = "[[workflow]]\nfile = \"preview\"\nname = \"Custom preview\"\n\n[workflow.on]\nworkflow_dispatch = {}\n\n[[workflow.job]]\nid = \"ok\"\ntimeout_minutes = 5\npermissions = { contents = \"read\" }\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"echo ok\"\n";
    let mut taken = view_with(&[APP], BASE_TOML)?;
    taken.files.insert(WORKFLOWS_CONFIG_PATH, custom_toml.as_bytes().to_vec());
    assert!(matches!(
        expected_files(&taken),
        Err(GenerateError::PreviewWorkflowTaken)
    ));
    let no_preview = BASE_TOML.trim_end_matches("[preview]\n");
    let mut untouched = view_with(&[APP], no_preview)?;
    untouched.files.insert(WORKFLOWS_CONFIG_PATH, custom_toml.as_bytes().to_vec());
    let custom_files = expected_files(&untouched)?;
    assert!(
        custom_files
            .get(&PREVIEW_WORKFLOW_PATH)
            .is_some_and(|text| text.contains("name: Custom preview"))
    );
    let mut plain_without = view_with(&[APP], no_preview)?;
    pin_helper(&mut plain_without, &at);
    let mut plain_files = expected_files(&plain_without)?;
    assert!(!plain_files.contains_key(&PREVIEW_WORKFLOW_PATH));
    let mut with_preview_repo = view_with(&[APP], BASE_TOML)?;
    pin_helper(&mut with_preview_repo, &at);
    let mut with_preview_files = expected_files(&with_preview_repo)?;
    assert_eq!(
        with_preview_files.remove(&RELEASE_WORKFLOW_PATH),
        plain_files.remove(&RELEASE_WORKFLOW_PATH)
    );
    assert!(with_preview_files.contains_key(&PREVIEW_WORKFLOW_PATH));
    Ok(())
}
