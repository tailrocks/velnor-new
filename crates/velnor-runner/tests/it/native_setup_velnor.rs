// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use anyhow::{Result, ensure};

use crate::mise_server::{Reply, Server};
use crate::mise_world::{SHA_PLACEHOLDER, World, assert_failed, job_fixture};
use crate::native_setup_velnor_support::{
    PIN, SCRIPT, VERSION, archive, digest_of, job, other_input, platform, populate_cas, refused,
    seed, with_script,
};

#[test]
fn setup_velnor_uses_the_warm_cas_binary_for_any_repository() -> Result<()> {
    let world = World::new()?;
    let digest = "a".repeat(64);
    let cas = populate_cas(&world, &digest)?;
    let (input, _) = platform();
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let scripted = with_script(
        &world,
        &base,
        "echo \"bin=$VELNOR_CI_BIN\"; command -v velnor-ci; \"$VELNOR_CI_BIN/velnor-ci\"",
    )?;
    let seed_root = world.root.join("no-seed");
    let ran = world.run(
        &scripted,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", "http://127.0.0.1:9"),
        ],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line(&format!(
            "velnor: velnor-ci {VERSION} ready in {}",
            cas.display()
        )),
        "{}",
        ran.stdout
    );
    ensure!(
        ran.has_line(&format!("bin={}", cas.display())),
        "{}",
        ran.stdout
    );
    ensure!(
        ran.has_line(&format!("{}/velnor-ci", cas.display())),
        "{}",
        ran.stdout
    );
    ensure!(ran.has_line("velnor-ci-ran"), "{}", ran.stdout);
    ensure!(!ran.stdout.contains("Downloading"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn setup_velnor_extracts_a_verified_seed_and_publishes_it() -> Result<()> {
    let world = World::new()?;
    world.init_workspace(true)?;
    let (input, triple) = platform();
    let bytes = archive(&[("velnor-ci", SCRIPT)])?;
    let digest = digest_of(&bytes);
    let seed_root = seed(&world, triple, &bytes)?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let scripted = with_script(
        &world,
        &base,
        "echo \"bin=$VELNOR_CI_BIN\"; \"$VELNOR_CI_BIN/velnor-ci\"",
    )?;
    let ran = world.run(
        &scripted,
        &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
    )?;
    let cas = world.store.join("tools/velnor-ci").join(&digest);
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line(&format!(
            "velnor: velnor-ci {VERSION} ready in {}",
            cas.display()
        )),
        "{}",
        ran.stdout
    );
    ensure!(
        ran.has_line(&format!("bin={}", cas.display())),
        "{}",
        ran.stdout
    );
    ensure!(ran.has_line("velnor-ci-ran"), "{}", ran.stdout);
    ensure!(cas.join("velnor-ci").is_file(), "the cas binary is missing");
    ensure!(
        std::fs::read_to_string(cas.join(".ready"))?.trim() == digest_of(SCRIPT),
        "the ready marker is not bound to the binary digest"
    );
    ensure!(
        std::fs::read_to_string(cas.join("archive.sha256"))?.trim() == digest,
        "the archive marker does not match"
    );
    Ok(())
}

#[test]
fn setup_velnor_downloads_a_release_archive_over_http() -> Result<()> {
    let world = World::new()?;
    world.init_workspace(true)?;
    let (input, triple) = platform();
    let bytes = archive(&[("velnor-ci", SCRIPT)])?;
    let digest = digest_of(&bytes);
    let server = Server::serve(Reply::Body(bytes))?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let scripted = with_script(&world, &base, "\"$VELNOR_CI_BIN/velnor-ci\"")?;
    let seed_root = world.root.join("no-seed");
    let ran = world.run(
        &scripted,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", &server.base()),
        ],
    )?;
    let cas = world.store.join("tools/velnor-ci").join(&digest);
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line(&format!(
            "Downloading {}/tools-v{VERSION}/velnor-ci-{triple}.tar.gz",
            server.base()
        )),
        "{}",
        ran.stdout
    );
    ensure!(ran.has_line("velnor-ci-ran"), "{}", ran.stdout);
    ensure!(cas.join("velnor-ci").is_file(), "the cas binary is missing");
    let requests = server.requests();
    ensure!(
        requests.first().is_some_and(
            |line| line.contains(&format!("/tools-v{VERSION}/velnor-ci-{triple}.tar.gz"))
        ),
        "{requests:?}"
    );
    Ok(())
}

#[test]
fn setup_velnor_reports_a_missing_release_and_never_activates() -> Result<()> {
    let world = World::new()?;
    let (input, triple) = platform();
    let server = Server::serve(Reply::Status(404))?;
    let digest = "b".repeat(64);
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let scripted = with_script(&world, &base, "echo velnor-ci-ran")?;
    let seed_root = world.root.join("no-seed");
    let ran = world.run(
        &scripted,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", &server.base()),
        ],
    )?;
    let prefix = format!(
        "::error title=setup-velnor::downloading velnor-ci-{triple}.tar.gz for velnor-ci {VERSION} failed: tools-v{VERSION} from 127.0.0.1:"
    );
    ensure!(
        ran.lines().iter().any(|line| line.starts_with(&prefix))
            && ran
                .lines()
                .iter()
                .any(|line| line.contains(&format!("; rust-ci-v{VERSION} from 127.0.0.1:"))),
        "{}",
        ran.stdout
    );
    assert_failed(&ran, "step 1 failed");
    ensure!(!ran.stdout.contains("velnor-ci-ran"), "{}", ran.stdout);
    ensure!(
        ran.lines()
            .iter()
            .all(|line| !line.starts_with("velnor: velnor-ci")),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_ignores_a_seed_with_the_wrong_sha256() -> Result<()> {
    let world = World::new()?;
    let (input, triple) = platform();
    let bytes = archive(&[("velnor-ci", SCRIPT)])?;
    let actual = digest_of(&bytes);
    let expected = "c".repeat(64);
    let seed_root = seed(&world, triple, &bytes)?;
    let server = Server::serve(Reply::Status(404))?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &expected,
    )?;
    let ran = world.run(
        &base,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", &server.base()),
        ],
    )?;
    let warning = format!(
        "::warning title=setup-velnor::the seed copy of velnor-ci-{triple}.tar.gz has SHA-256 {actual}, not {expected}; ignoring the seed archive"
    );
    ensure!(ran.has_line(&warning), "{warning}\n{}", ran.stdout);
    assert_failed(&ran, "step 1 failed");
    Ok(())
}

#[test]
fn setup_velnor_rejects_an_archive_with_two_velnor_ci_members() -> Result<()> {
    let world = World::new()?;
    let (input, triple) = platform();
    let bytes = archive(&[("velnor-ci", SCRIPT), ("velnor-ci", SCRIPT)])?;
    let digest = digest_of(&bytes);
    let seed_root = seed(&world, triple, &bytes)?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let ran = world.run(
        &base,
        &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
    )?;
    assert_failed(
        &ran,
        &format!(
            "::error title=setup-velnor::velnor-ci-{triple}.tar.gz must hold exactly one velnor-ci member, found 2. velnor-ci was not installed"
        ),
    );
    let staging: Vec<PathBuf> = std::fs::read_dir(world.temp())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("velnor-ci-"))
        })
        .collect();
    ensure!(staging.is_empty(), "{staging:?}");
    Ok(())
}

#[test]
fn setup_velnor_matches_input_names_case_insensitively() -> Result<()> {
    let world = World::new()?;
    let digest = "a".repeat(64);
    populate_cas(&world, &digest)?;
    let (input, _) = platform();
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("Version", VERSION)),
        &input.to_ascii_uppercase(),
        &digest,
    )?;
    let scripted = with_script(&world, &base, "\"$VELNOR_CI_BIN/velnor-ci\"")?;
    let seed_root = world.root.join("no-seed");
    let ran = world.run(
        &scripted,
        &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line("velnor-ci-ran"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn setup_velnor_refuses_a_bad_pin_before_any_step_runs() -> Result<()> {
    let world = World::new()?;
    let (input, _) = platform();
    let job = job(
        &world,
        "example-org/example-gateway",
        "main",
        Some(("version", VERSION)),
        input,
        &"a".repeat(64),
    )?;
    refused(
        &world,
        &job,
        "unsupported: setup-velnor reference 'main' is not a 40 digit commit sha",
    )
}

#[test]
fn setup_velnor_refuses_unknown_inputs_and_a_missing_version_before_any_step() -> Result<()> {
    let world = World::new()?;
    let bad = world.with_text(
        &job_fixture("setup_velnor_bad_input"),
        &[(SHA_PLACEHOLDER, PIN)],
    )?;
    refused(
        &world,
        &bad,
        "unsupported: setup-velnor input 'bogus' is not supported by velnor-runner",
    )?;
    let missing = world.with_text(
        &job_fixture("setup_velnor_no_version"),
        &[(SHA_PLACEHOLDER, PIN)],
    )?;
    refused(
        &world,
        &missing,
        "unsupported: setup-velnor input 'version' is required",
    )
}

#[test]
fn setup_velnor_reports_invalid_versions_and_missing_digests() -> Result<()> {
    let world = World::new()?;
    let (input, _) = platform();
    let seed_root = world.root.join("no-seed");
    let bad_version = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", "x")),
        input,
        &"a".repeat(64),
    )?;
    let ran = world.run(
        &bad_version,
        &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
    )?;
    assert_failed(
        &ran,
        "::error title=setup-velnor::version 'x' must be MAJOR.MINOR.PATCH, digits only",
    );
    let no_sha = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        other_input(),
        &"a".repeat(64),
    )?;
    let ran = world.run(
        &no_sha,
        &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
    )?;
    let platform_name = platform().0.trim_start_matches("sha256-");
    assert_failed(
        &ran,
        &format!("::error title=setup-velnor::no SHA-256 was given for {platform_name}"),
    );
    Ok(())
}
