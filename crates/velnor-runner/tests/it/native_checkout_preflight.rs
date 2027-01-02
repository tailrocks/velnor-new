// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::exec_support::{Ran, Scratch};
use crate::native_checkout::{Rig, finish, git};
use crate::native_checkout_inputs::MARKER_STEP;

const AFTER_PERSIST: &str = "\"lit\": \"false\"\n            }\n          }";

fn persist_pair(name: &str, value: &str) -> String {
    format!(
        "{{ \"key\": {{ \"type\": 0, \"lit\": \"{name}\" }}, \"value\": {{ \"type\": 0, \"lit\": \"{value}\" }} }}"
    )
}

fn ran_step_one(ran: &Ran) -> bool {
    ran.stdout.contains("step-one-marker") || ran.stderr.contains("step-one-marker")
}

#[test]
fn a_differently_cased_checkout_reference_selects_the_native_adapter() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &rig.server_url(),
        &[(
            "\"Name\": \"actions/checkout\"",
            "\"Name\": \"Actions/Checkout\"",
        )],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_eq!(git(&scratch.workspace(), &["rev-parse", "HEAD"])?, rig.head);
    Ok(())
}

#[test]
fn an_unpinned_checkout_revision_is_refused_before_its_first_step() -> Result<()> {
    let rig = Rig::new()?;
    let pinned = "3d3c42e5aac5ba805825da76410c181273ba90b1";
    let from = format!("\"Ref\": \"{pinned}\"");
    for revision in ["0123456789abcdef0123456789abcdef01234567", "v7", "v7.0.1"] {
        let to = format!("\"Ref\": \"{revision}\"");
        let job = rig.job_edit(
            "checkout_depth1",
            &rig.head,
            &rig.server_url(),
            &[("\"Steps\": [", MARKER_STEP), (&from, &to)],
        )?;
        let scratch = Scratch::new()?;
        let kept = scratch.workspace().join("kept");
        std::fs::create_dir_all(scratch.workspace())?;
        std::fs::write(&kept, "kept")?;
        let ran = finish(rig.start(&job, &scratch)?)?;
        let line = format!(
            "unsupported: actions/checkout@{revision} is not the actions/checkout revision \
             {pinned} pinned in .velnor/version-policy.toml"
        );
        assert_eq!(
            ran.code,
            Some(1),
            "{revision}\n{}\n{}",
            ran.stdout,
            ran.stderr
        );
        assert!(
            ran.has_line(&line),
            "{revision}\n{}\n{}",
            ran.stdout,
            ran.stderr
        );
        assert!(!ran_step_one(&ran), "step 1 ran");
        assert!(!rig.trace().exists(), "git ran");
        let mut names = Vec::new();
        for entry in std::fs::read_dir(scratch.workspace())? {
            names.push(entry?.file_name());
        }
        assert_eq!(names, [std::ffi::OsString::from("kept")]);
        assert_eq!(std::fs::read(&kept)?, b"kept");
    }
    Ok(())
}

#[test]
fn a_second_declaration_of_an_input_is_refused_whatever_its_case() -> Result<()> {
    let rig = Rig::new()?;
    let later_true = format!(
        "\"lit\": \"false\"\n            }}\n          }},\n          {}",
        persist_pair("PERSIST-CREDENTIALS", "true")
    );
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &rig.server_url(),
        &[("\"Steps\": [", MARKER_STEP), (AFTER_PERSIST, &later_true)],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout
            .contains("'PERSIST-CREDENTIALS' is already defined"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!ran_step_one(&ran), "step 1 ran");
    assert!(!rig.trace().exists(), "git ran");
    Ok(())
}

#[test]
fn a_later_declaration_in_another_case_cannot_restore_persist_credentials_false() -> Result<()> {
    let rig = Rig::new()?;
    let later_false = format!(
        "\"lit\": \"true\"\n            }}\n          }},\n          {}",
        persist_pair("PERSIST-CREDENTIALS", "false")
    );
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &rig.server_url(),
        &[(AFTER_PERSIST, &later_false)],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout
            .contains("'PERSIST-CREDENTIALS' is already defined"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!rig.trace().exists(), "git ran");
    Ok(())
}

#[test]
fn a_job_whose_facts_cannot_be_built_is_refused_before_its_first_step() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &rig.server_url(),
        &[
            ("\"Steps\": [", MARKER_STEP),
            ("\"k\": \"repository_id\"", "\"k\": \"renamed_id\""),
        ],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.has_line("unsupported: trusted facts: repository_id is missing"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!ran_step_one(&ran), "step 1 ran");
    assert!(!rig.trace().exists(), "git ran");
    Ok(())
}

#[test]
fn an_http_server_that_is_not_loopback_is_refused_before_its_first_step() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        "http://velnor-admission.invalid/base",
        &[("\"Steps\": [", MARKER_STEP)],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    let refusal = ran
        .stdout
        .lines()
        .chain(ran.stderr.lines())
        .find(|line| line.contains("http://velnor-admission.invalid"))
        .unwrap_or_default();
    assert!(
        !refusal.is_empty() && !refusal.contains("/base"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!ran_step_one(&ran), "step 1 ran");
    assert!(!rig.trace().exists(), "git ran");
    Ok(())
}

#[test]
fn a_sha_256_commit_is_refused_before_its_first_step() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &"a".repeat(64),
        &rig.server_url(),
        &[("\"Steps\": [", MARKER_STEP)],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout
            .contains("SHA-256 repositories are not supported by velnor-runner"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!ran_step_one(&ran), "step 1 ran");
    assert!(!rig.trace().exists(), "git ran");
    Ok(())
}

#[test]
fn over_long_server_key_is_refused_at_admission() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_depth1",
        &rig.head,
        &format!("https://{}", "a".repeat(250)),
        &[("\"Steps\": [", MARKER_STEP)],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout.contains("is too long for a mirror directory"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!ran_step_one(&ran), "step 1 ran");
    assert!(!rig.trace().exists(), "git ran");
    Ok(())
}

#[test]
fn an_invalid_ref_is_refused_before_the_first_step() -> Result<()> {
    let rig = Rig::new()?;
    let invalid = [
        "--upload-pack=evil",
        "a..b",
        "a b",
        "a~1",
        "a^b",
        "a@{0}",
        "a:b",
        "a?b",
        "a*b",
        "a[b",
        "a\\b",
        "a.lock",
        "a//b",
        "refs/heads/",
        "a\u{1}b",
    ];
    for text in invalid {
        let quoted = serde_json::to_string(text)?;
        let replacement = format!("\"lit\": {quoted}");
        let job = rig.job_edit(
            "checkout_ref_outputs",
            &rig.head,
            &rig.server_url(),
            &[
                ("\"Steps\": [", MARKER_STEP),
                ("\"lit\": \"feature\"", &replacement),
            ],
        )?;
        let scratch = Scratch::new()?;
        let ran = finish(rig.start(&job, &scratch)?)?;
        let expected = format!(
            "unsupported: actions/checkout input 'ref' is not a valid git reference: '{}'",
            text.trim()
        );
        assert_eq!(
            ran.code,
            Some(1),
            "{text:?}\n{}\n{}",
            ran.stdout,
            ran.stderr
        );
        assert!(
            ran.stdout.contains(&expected) || ran.stderr.contains(&expected),
            "{text:?}\n{}\n{}",
            ran.stdout,
            ran.stderr
        );
        assert!(!ran_step_one(&ran), "{text:?}: step 1 ran");
        assert!(!rig.trace().exists(), "{text:?}: git ran");
        assert!(!scratch.workspace().join(".git").exists());
    }
    Ok(())
}

#[test]
fn an_invalid_sparse_cone_mode_is_refused_before_the_first_step() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_sparse",
        &rig.head,
        &rig.server_url(),
        &[
            ("\"Steps\": [", MARKER_STEP),
            ("\"lit\": \"true\"", "\"lit\": \"maybe\""),
        ],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    let expected = "unsupported: actions/checkout input 'sparse-checkout-cone-mode' must be true or false, got 'maybe'";
    assert!(
        ran.stdout.contains(expected) || ran.stderr.contains(expected),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!ran_step_one(&ran), "step 1 ran");
    assert!(!rig.trace().exists(), "git ran");
    assert!(!scratch.workspace().join(".git").exists());
    Ok(())
}

#[test]
fn an_unresolvable_ref_fails_the_checkout_without_touching_the_workspace() -> Result<()> {
    let rig = Rig::new()?;
    let job = rig.job_edit(
        "checkout_ref_outputs",
        &rig.head,
        &rig.server_url(),
        &[("\"lit\": \"feature\"", "\"lit\": \"missing-branch\"")],
    )?;
    let scratch = Scratch::new()?;
    let ran = finish(rig.start(&job, &scratch)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(
        ran.stdout
            .contains("checkout: the ref 'missing-branch' was not found")
            || ran
                .stderr
                .contains("checkout: the ref 'missing-branch' was not found"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    assert!(!scratch.workspace().join(".git").exists());
    Ok(())
}
