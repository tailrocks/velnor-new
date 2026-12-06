// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::pipeline::workflow;
use crate::private_sources::{SECTION, jobs, private_repo};

#[test]
fn a_section_without_environment_or_signing_key_or_with_a_bad_one_is_refused_naming_the_key()
-> TestResult {
    for key in ["environment", "signing_public_key"] {
        let prefix = format!("{key} =");
        let kept: Vec<&str> = SECTION
            .lines()
            .filter(|line| !line.starts_with(&prefix))
            .collect();
        let section = format!("{}\n", kept.join("\n"));
        let repo = private_repo(&["Cargo.toml"], &section, "0.1.125")?;
        let error = workflow(&repo)
            .err()
            .ok_or("a section without the key was accepted")?;
        assert!(error.to_string().contains(key), "{key}: {error}");
    }
    for (from, to, key) in [
        (
            "environment = 'private-sources'",
            "environment = 'a b'",
            "private_sources.environment",
        ),
        (
            "environment = 'private-sources'",
            "environment = ''",
            "private_sources.environment",
        ),
        (
            "signing_public_key = '",
            "signing_public_key = 'zz",
            "private_sources.signing_public_key",
        ),
    ] {
        let repo = private_repo(&["Cargo.toml"], &SECTION.replace(from, to), "0.1.125")?;
        let error = workflow(&repo).err().ok_or("a bad value was accepted")?;
        assert!(error.to_string().contains(key), "{key}: {error}");
    }
    let repo = private_repo(&["Cargo.toml"], SECTION, "0.1.125")?;
    assert!(workflow(&repo).is_ok());
    Ok(())
}

#[test]
fn a_sources_cache_hit_skips_the_fetch_and_a_miss_runs_it() -> TestResult {
    let repo = private_repo(&["Cargo.toml", "tools/Cargo.toml"], SECTION, "0.1.125")?;
    let text = workflow(&repo)?;
    let mut fetches = 0;
    for job in jobs(&text)? {
        for step in job["steps"].as_array().into_iter().flatten() {
            let fetching = step["run"]
                .as_str()
                .is_some_and(|run| run.contains("\"$VELNOR_EXEC\" fetch "));
            if fetching {
                fetches += 1;
                let guard = step["if"].as_str().unwrap_or_default();
                assert!(
                    guard.contains("steps.sources_") && guard.contains("cache-hit != 'true'"),
                    "{guard}"
                );
            }
        }
    }
    assert!(fetches >= 2, "{text}");
    Ok(())
}
