// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoView;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use super::{HANDOFF_SECTION, PRODUCER, release_repo};
use crate::facts::TestResult;
use crate::image_workflow::sample;
use crate::private_sources::private_repo;
use crate::yaml_tree::document;

const LABEL: &str = "ubuntu-26.04-scale-set";
const DIGEST_LINE: &str = "# velnor-gen-sha256: ";

fn with_runner(mut view: RepoView, label: &str) -> Result<RepoView, Box<dyn Error>> {
    let config = String::from_utf8(view.files.remove(&CONFIG_PATH).ok_or("no config")?)?;
    let keyed = config.replace(
        "[private_sources]\n",
        &format!("[private_sources]\nrunner = '{label}'\n"),
    );
    view.files.insert(CONFIG_PATH, keyed.into_bytes());
    Ok(view)
}

fn pinned(mut view: RepoView, version: &str) -> Result<RepoView, Box<dyn Error>> {
    let lock = String::from_utf8(view.files.remove(&LOCK_PATH).ok_or("no lock")?)?;
    view.files.insert(
        LOCK_PATH,
        lock.replace("0.1.126", version)
            .replace("0.1.132", version)
            .replace("0.1.143", version)
            .into_bytes(),
    );
    Ok(view)
}

#[test]
fn a_configured_runner_changes_only_where_each_private_sources_job_runs() -> TestResult {
    let scale_set = format!("runner = '{LABEL}'\nhosted = false\n{HANDOFF_SECTION}");
    let mut moved = BTreeSet::new();
    for view in [release_repo(&scale_set)?, sample("image-private-handoff")?] {
        let view = pinned(view, "0.1.143")?;
        let default = expected_files(&view)?;
        let configured = expected_files(&with_runner(view, LABEL)?)?;
        assert!(default.keys().eq(configured.keys()));
        for (path, before) in &default {
            let after = configured.get(path).ok_or("file missing")?;
            if !before.contains(&format!("\n  {PRODUCER}:\n")) {
                assert_eq!(before, after, "{path}");
                continue;
            }
            assert_eq!(
                document(before)?["jobs"][PRODUCER]["runs-on"],
                "ubuntu-26.04",
                "{path}"
            );
            assert_eq!(
                document(after)?["jobs"][PRODUCER]["runs-on"],
                LABEL,
                "{path}"
            );
            assert_eq!(before.lines().count(), after.lines().count(), "{path}");
            let changed: Vec<(&str, &str)> = before
                .lines()
                .zip(after.lines())
                .filter(|(was, now)| was != now && !was.starts_with(DIGEST_LINE))
                .collect();
            assert_eq!(
                changed,
                [(
                    "    runs-on: ubuntu-26.04",
                    format!("    runs-on: {LABEL}").as_str()
                )],
                "{path}"
            );
            moved.insert(path.to_string());
        }
    }
    assert_eq!(
        moved.into_iter().collect::<Vec<_>>(),
        [
            ".github/workflows/ci.yml",
            ".github/workflows/image.yml",
            ".github/workflows/release.yml",
        ]
    );
    Ok(())
}

fn refusal(label: &str, helper: &str) -> Result<GenerateError, Box<dyn Error>> {
    let repo = private_repo(&["Cargo.toml"], HANDOFF_SECTION, helper)?;
    Ok(expected_files(&with_runner(repo, label)?)
        .err()
        .ok_or_else(|| format!("accepted {label:?} at {helper}"))?)
}

#[test]
fn a_runner_label_the_job_cannot_use_is_refused() -> TestResult {
    for label in ["windows-2025", "two words", ""] {
        let error = refusal(label, "0.1.129")?.to_string();
        assert!(error.contains("private_sources.runner"), "{label:?}: {error}");
    }
    for label in ["ubuntu-26.04-arm", "arc-sources"] {
        let error = refusal(label, "0.1.129")?.to_string();
        assert!(
            error.contains("job private-sources") && error.contains("not a linux x64 runner"),
            "{label}: {error}"
        );
    }
    assert!(matches!(
        refusal(LABEL, "0.1.127")?,
        GenerateError::ConfigKeyHelperTooOld {
            key: "private_sources.runner",
            first: (0, 1, 129),
            ..
        }
    ));
    Ok(())
}
