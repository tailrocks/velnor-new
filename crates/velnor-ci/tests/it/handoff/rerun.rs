// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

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
