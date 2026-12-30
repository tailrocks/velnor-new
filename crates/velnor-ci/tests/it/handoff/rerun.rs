// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::handoff_recipients::encode_public;

use super::hold::hold;
use super::waiting::minutes_ago;
use super::world::{TestResult, recipients, stderr, write};
use super::{ASSET_BYTES, assert_untouched, fill_cargo_home, fixture};

#[test]
fn handoff_a_failed_recipient_makes_the_rerun_seal_to_its_new_key_and_to_no_green_sibling()
-> TestResult {
    let f = fixture("handoff-rerun")?;
    let (world, server) = (&f.world, &f.world.server);
    let b = world.job("test-b")?;
    world.keygen(&b)?;
    let list = recipients(&[
        ("test-a", "test-a", 30, &[0]),
        ("test-b", "test-b", 30, &[]),
    ]);
    let first = world.seal(&f.sealer, &list, &["--asset", &f.asset])?;
    assert!(first.status.success(), "{}", stderr(&first));
    server.finish_job("test-a", "failure");
    server.finish_job("test-b", "success");
    let held = hold(world, &list, "5")?;
    assert_eq!(held.status.code(), Some(1), "{}", stderr(&held));

    server.rerun(&["test-a", "private-sources"], &minutes_ago(0));
    let sealer = world.job("sealer-2")?;
    fill_cargo_home(&sealer.cargo(), "dep-1")?;
    write(&sealer.work().join("vendor/tool.bin"), ASSET_BYTES)?;
    let again = world.job_named("test-a", "test-a-2")?;
    assert_ne!(world.keygen(&again)?, f.public);
    let staged = world.stage(&sealer, "test-a", &sealer.cargo())?;
    assert!(staged.status.success(), "{staged:?}");
    let second = world.seal(&sealer, &list, &["--asset", &f.asset])?;
    assert!(second.status.success(), "{}", stderr(&second));
    assert!(!server.has_artifact("velnor-sources-test-b-2"));
    let opened = world.open(&again, "test-a", &["--asset", &f.asset])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    assert!(again.cargo().join("git/db/dep-1/HEAD").is_file());

    server.finish_job("test-a", "success");
    let held = hold(world, &list, "5")?;
    assert!(held.status.success(), "{}", stderr(&held));
    Ok(())
}

#[test]
fn handoff_open_names_rerun_all_jobs_when_private_sources_did_not_run_in_this_attempt() -> TestResult
{
    for conclusion in ["success", "failure"] {
        let f = fixture(&format!("handoff-carried-{conclusion}"))?;
        let server = &f.world.server;
        server.set_job(
            "private-sources",
            "completed",
            Some(conclusion),
            Some(&minutes_ago(30)),
        );
        server.rerun(&["test-a"], &minutes_ago(5));
        let output = f.open_a()?;
        assert!(!output.status.success());
        let message = stderr(&output);
        assert!(
            message.contains("did not run in this attempt")
                && message.contains("use Re-run all jobs"),
            "{message}"
        );
        assert_untouched(&f.a);
    }
    Ok(())
}

#[test]
fn handoff_open_gives_no_carried_over_advice_when_private_sources_ran_in_this_attempt() -> TestResult
{
    let f = fixture("handoff-not-carried")?;
    f.world
        .server
        .rerun(&["test-a", "private-sources"], &minutes_ago(5));
    f.world.server.set_job(
        "private-sources",
        "completed",
        Some("failure"),
        Some(&minutes_ago(4)),
    );
    let output = f.open_a()?;
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("private-sources ended with failure")
            && !message.contains("did not run in this attempt"),
        "{message}"
    );
    Ok(())
}

#[test]
fn handoff_seal_ignores_carried_over_recipient_entries_in_any_conclusion() -> TestResult {
    for (conclusion, with_key) in [("cancelled", true), ("skipped", false)] {
        let f = fixture(&format!("handoff-seal-carried-{conclusion}"))?;
        let server = &f.world.server;
        server.rerun(&[], &minutes_ago(5));
        f.world.keygen(&f.a)?;
        server.set_job(
            "test-b",
            "completed",
            Some(conclusion),
            Some(&minutes_ago(10)),
        );
        if with_key {
            let key = encode_public(&f.public);
            server.set_steps("test-b", &[&format!("velnor-key {key}")], 0);
        }
        let list = recipients(&[
            ("test-a", "test-a", 30, &[0]),
            ("test-b", "test-b", 30, &[]),
        ]);
        let output = f.world.seal(&f.sealer, &list, &["--asset", &f.asset])?;
        assert!(output.status.success(), "{conclusion}: {}", stderr(&output));
        assert!(
            server.has_artifact("velnor-sources-test-a-2"),
            "{conclusion}"
        );
        assert!(
            !server.has_artifact("velnor-sources-test-b-2"),
            "{conclusion}"
        );
        assert_eq!(server.count("attempt"), 1, "{conclusion}");
    }
    Ok(())
}

#[test]
fn handoff_seal_uses_a_current_attempt_entry_beside_a_carried_over_one() -> TestResult {
    let f = fixture("handoff-seal-carried-mixed")?;
    let server = &f.world.server;
    server.rerun(&[], &minutes_ago(5));
    f.world.keygen(&f.a)?;
    let key = encode_public(&f.public);
    server.set_job(
        "test-b",
        "completed",
        Some("cancelled"),
        Some(&minutes_ago(10)),
    );
    server.add_job("test-b", "in_progress", None, Some(&minutes_ago(1)));
    server.set_steps("test-b", &[&format!("velnor-key {key}")], 0);
    let list = recipients(&[
        ("test-a", "test-a", 30, &[0]),
        ("test-b", "test-b", 30, &[]),
    ]);
    let output = f.world.seal(&f.sealer, &list, &["--asset", &f.asset])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(server.has_artifact("velnor-sources-test-b-2"));
    assert_eq!(server.count("attempt"), 1);
    Ok(())
}

#[test]
fn handoff_seal_reads_attempt_metadata_only_above_attempt_one() -> TestResult {
    let f = fixture("handoff-seal-attempt-one")?;
    let list = recipients(&[("test-a", "test-a", 30, &[0])]);
    let sealed = f.world.seal(&f.sealer, &list, &["--asset", &f.asset])?;
    assert!(sealed.status.success(), "{}", stderr(&sealed));
    assert_eq!(f.world.server.count("attempt"), 0);
    Ok(())
}
