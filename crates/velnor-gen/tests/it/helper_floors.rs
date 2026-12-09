// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! A pin one release below the first `velnor-ci` that works must not get the
//! rendering. Each case renders with a config and a pin, and checks whether the
//! generator refuses the pin with the matching `*HelperTooOld` error.

use std::error::Error;

use velnor_rust::LOCK_PATH;

use crate::facts::path;
use crate::lock_archive::archive_lock_at;
use crate::pipeline::{pin_helper, view, workflow};

const DOCS: &str = "docs = \"post_merge\"\n";
const CHECK_ALONE: &str = "check_alone = \"post_merge\"\n";
const LABEL: &str = "pr_ci = \"label\"\n";

/// The rendering error for `config` pinned at `version`, or an empty string.
fn refusal(config: &str, version: &str) -> Result<String, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], None)?;
    pin_helper(&mut repo, version)?;
    repo.files
        .insert(path(".velnor/rust-ci.toml")?, config.as_bytes().to_vec());
    Ok(match workflow(&repo) {
        Ok(_) => String::new(),
        Err(error) => format!("{error:?}"),
    })
}

fn nextest_refusal(config: &str, version: &str) -> Result<String, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], None)?;
    pin_helper(&mut repo, version)?;
    let path = path(".config/nextest.toml")?;
    repo.tracked_paths.insert(path.clone());
    repo.files.insert(path, config.as_bytes().to_vec());
    Ok(match workflow(&repo) {
        Ok(_) => String::new(),
        Err(error) => format!("{error:?}"),
    })
}

#[test]
fn inherited_nextest_weakenings_require_the_first_helper_that_reports_them()
-> Result<(), Box<dyn Error>> {
    let config = "[profile.base]\nretries = 2\n\n[profile.ci]\ninherits = \"base\"\n";
    let refused = nextest_refusal(config, "0.1.125")?;
    assert!(
        refused.contains("NextestWeakeningHelperTooOld"),
        "{refused}"
    );
    assert_eq!(nextest_refusal(config, "0.1.126")?, "");
    assert_eq!(nextest_refusal("[profile.ci]\nretries = 2\n", "0.1.125")?, "");
    Ok(())
}

#[test]
fn dotted_custom_profiles_keep_the_inherited_nextest_helper_floor()
-> Result<(), Box<dyn Error>> {
    let configs = [
        "[profile.\"ci.base\"]\nretries = 2\n\n[profile.ci]\ninherits = \"ci.base\"\n",
        "[profile.\"default.custom\"]\nretries = 2\n\n[profile.ci]\ninherits = \"default.custom\"\n",
    ];
    for config in configs {
        let refused = nextest_refusal(config, "0.1.125")?;
        assert!(
            refused.contains("NextestWeakeningHelperTooOld"),
            "{config}: {refused}"
        );
        assert_eq!(nextest_refusal(config, "0.1.126")?, "");
    }
    Ok(())
}

#[test]
fn platform_default_filter_overrides_need_the_new_helper_floor()
-> Result<(), Box<dyn Error>> {
    let config = "[[profile.default.overrides]]\nplatform = \"cfg(windows)\"\ndefault-filter = \"not test(slow)\"\n";
    let refused = nextest_refusal(config, "0.1.125")?;
    assert!(
        refused.contains("NextestWeakeningHelperTooOld"),
        "{refused}"
    );
    assert_eq!(nextest_refusal(config, "0.1.126")?, "");
    Ok(())
}

#[test]
fn post_merge_docs_are_refused_before_the_helper_defers_them() -> Result<(), Box<dyn Error>> {
    let refused = refusal(DOCS, "0.1.96")?;
    assert!(refused.contains("DocsHelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn post_merge_docs_render_on_the_first_helper_that_defers_them() -> Result<(), Box<dyn Error>> {
    let refused = refusal(DOCS, "0.1.97")?;
    assert!(!refused.contains("HelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn post_merge_check_alone_is_refused_before_the_helper_defers_it() -> Result<(), Box<dyn Error>> {
    let refused = refusal(CHECK_ALONE, "0.1.96")?;
    assert!(refused.contains("CheckAloneHelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn post_merge_check_alone_renders_on_the_first_helper_that_defers_it() -> Result<(), Box<dyn Error>>
{
    let refused = refusal(CHECK_ALONE, "0.1.97")?;
    assert!(!refused.contains("HelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn pr_ci_label_is_refused_before_the_helper_knows_the_key() -> Result<(), Box<dyn Error>> {
    let refused = refusal(LABEL, "0.1.87")?;
    assert!(refused.contains("ConfigKeyHelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn pr_ci_label_is_refused_before_the_helper_that_carries_the_verdict() -> Result<(), Box<dyn Error>> {
    let refused = refusal(LABEL, "0.1.124")?;
    assert!(refused.contains("ConfigKeyHelperTooOld"), "{refused}");
    assert!(refused.contains("1, 125"), "{refused}");
    Ok(())
}

#[test]
fn pr_ci_label_renders_on_the_first_helper_that_carries_the_verdict() -> Result<(), Box<dyn Error>> {
    let refused = refusal(LABEL, "0.1.125")?;
    assert_eq!(refused, "");
    Ok(())
}

const CACHE_DEBUG: &str = "cache_debug = true\n";
const REQUIRED_CHECK: &str = "required_check = \"Gate\"\n";

#[test]
fn cache_debug_is_refused_before_the_helper_knows_the_key() -> Result<(), Box<dyn Error>> {
    let refused = refusal(CACHE_DEBUG, "0.1.81")?;
    assert!(refused.contains("ConfigKeyHelperTooOld"), "{refused}");
    assert!(refused.contains("cache_debug"), "{refused}");
    Ok(())
}

#[test]
fn cache_debug_renders_on_the_first_helper_that_knows_the_key() -> Result<(), Box<dyn Error>> {
    let refused = refusal(CACHE_DEBUG, "0.1.82")?;
    assert!(!refused.contains("HelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn a_required_check_name_is_refused_before_the_helper_reads_it() -> Result<(), Box<dyn Error>> {
    let refused = refusal(REQUIRED_CHECK, "0.1.96")?;
    assert!(refused.contains("RequiredCheckHelperTooOld"), "{refused}");
    Ok(())
}

#[test]
fn a_required_check_name_renders_on_the_first_helper_that_reads_it() -> Result<(), Box<dyn Error>> {
    let refused = refusal(REQUIRED_CHECK, "0.1.97")?;
    assert!(!refused.contains("HelperTooOld"), "{refused}");
    Ok(())
}

const GENERATED_CHECK: &str = "[[lint]]\nkind = 'generated-check'\n";

fn archived_refusal(config: &str, version: &str) -> Result<String, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], None)?;
    repo.tracked_paths.insert(LOCK_PATH);
    repo.files
        .insert(LOCK_PATH, archive_lock_at(version)?.into_bytes());
    repo.files
        .insert(path(".velnor/rust-ci.toml")?, config.as_bytes().to_vec());
    Ok(match workflow(&repo) {
        Ok(_) => String::new(),
        Err(error) => format!("{error:?}"),
    })
}

#[test]
fn generated_check_lint_is_refused_before_the_helper_reads_its_kind() -> Result<(), Box<dyn Error>>
{
    let refused = archived_refusal(GENERATED_CHECK, "0.1.108")?;
    assert!(refused.contains("ConfigKeyHelperTooOld"), "{refused}");
    assert!(refused.contains("generated-check"), "{refused}");
    Ok(())
}

#[test]
fn generated_check_lint_renders_on_the_first_helper_that_reads_its_kind()
-> Result<(), Box<dyn Error>> {
    let refused = archived_refusal(GENERATED_CHECK, "0.1.110")?;
    assert!(!refused.contains("HelperTooOld"), "{refused}");
    Ok(())
}
