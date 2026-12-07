// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;

use velnor_ci::homebrew_verify::{HomebrewVerifyError, check_case_collisions};

use super::cli_server::{
    Routes, Run, Server, add_recorded_taskrock_files, add_world, exists, start, text,
};
use super::world::{TASKROCK_IDENTITY, World, document, platforms};

fn setup(name: &str) -> (Run, Server, World) {
    let world = World::taskrock();
    let mut routes = Routes::new();
    add_world(&mut routes, &world);
    add_recorded_taskrock_files(&mut routes);
    let server = start(routes);
    let run = Run::new(name, &document(TASKROCK_IDENTITY, &platforms("taskrock")));
    (run, server, world)
}

#[test]
fn cli_case_collisions_are_refused_before_requests_or_writes() -> std::io::Result<()> {
    let (run, server, _) = setup("case-collision");
    let probe = run.root().join("case-sensitivity-probe");
    fs::create_dir(&probe)?;
    fs::write(probe.join("a"), "")?;
    let case_sensitive = !probe.join("A").exists();
    fs::remove_dir_all(&probe)?;

    let colliding_paths = ["Formula/taskrock.rb", "formula/taskrock.rb"];
    if !case_sensitive {
        assert!(matches!(
            check_case_collisions(colliding_paths),
            Err(HomebrewVerifyError::CaseCollision { .. })
        ));
        return Ok(());
    }

    fs::create_dir(run.checkout.join("formula"))?;
    fs::write(run.checkout.join("Formula/taskrock.rb"), "first")?;
    fs::write(run.checkout.join("formula/taskrock.rb"), "second")?;
    let candidate = run.candidate.to_string_lossy().into_owned();
    let output = run
        .command(
            &server,
            &[
                "--candidate-dir",
                &candidate,
                "--formula",
                "taskrock",
                "--tag",
                "v0.4.1",
            ],
        )
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        text(&output).contains("differ only in case"),
        "{}",
        text(&output)
    );
    assert_eq!(server.requests(), Vec::<String>::new());
    assert!(!exists(&run.candidate));
    assert_eq!(run.outputs(), "");
    assert_eq!(run.shim_calls(), Vec::new());
    Ok(())
}

#[test]
fn cli_case_collisions_outside_managed_paths_do_not_refuse_updates() -> std::io::Result<()> {
    let (run, server, world) = setup("unmanaged-case-collision");
    let probe = run.root().join("case-sensitivity-probe");
    fs::create_dir(&probe)?;
    fs::write(probe.join("a"), "")?;
    let case_sensitive = !probe.join("A").exists();
    fs::remove_dir_all(&probe)?;
    if !case_sensitive {
        return Ok(());
    }

    fs::create_dir(run.checkout.join("Docs"))?;
    fs::create_dir(run.checkout.join("docs"))?;
    fs::write(run.checkout.join("Docs/guide.md"), "first")?;
    fs::write(run.checkout.join("docs/guide.md"), "second")?;
    let output = run
        .command(&server, &["--formula", "taskrock", "--tag", "v0.4.1"])
        .output()?;
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
    assert_eq!(run.outputs(), "any_changed=true\n");
    Ok(())
}

#[cfg(unix)]
#[test]
fn cli_ignores_non_utf8_root_entries() -> std::io::Result<()> {
    let (run, server, world) = setup("non-utf8-root-entry");
    match fs::write(
        run.checkout
            .join(std::ffi::OsStr::from_bytes(b"unrelated-\xff")),
        "ignored",
    ) {
        Ok(()) => {}
        Err(error) if error.raw_os_error() == Some(libc::EILSEQ) => return Ok(()),
        Err(error) => return Err(error),
    }
    let output = run
        .command(&server, &["--formula", "taskrock", "--tag", "v0.4.1"])
        .output()?;
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        run.candidate_formula("taskrock"),
        Some(world.expected("taskrock"))
    );
    Ok(())
}
