// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;
use velnor_ci::telemetry::GraphCoverage;

fn demo_depends_on_other() -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = fixture_workspace()?;
    repo.write_all(&[
        ("Cargo.toml", "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n[workspace]\nmembers=['other']\nresolver='2'\n[dependencies]\nother={path='other'}\n"),
        ("Cargo.lock", "version = 4\n[[package]]\nname='demo'\nversion='0.1.0'\ndependencies=['other']\n[[package]]\nname='other'\nversion='0.1.0'\n"),
    ]);
    commit_workspace(&repo)?;
    Ok(repo)
}

fn touch(repo: &Repo, source: &str) -> ResultTest {
    fs::File::options()
        .write(true)
        .open(repo.root().join(source))?
        .set_modified(std::time::SystemTime::now())?;
    Ok(())
}

#[test]
fn a_new_graph_unit_does_not_excuse_a_rebuilt_retained_dependent() -> ResultTest {
    let repo = demo_depends_on_other()?;
    cargo_check(&repo, "push", "2", &["-p", "demo"])?;
    let producer = hashes(&captured(&repo)?, "demo");
    save(&repo, "push", "2")?;
    restore(&repo, "schedule", "3")?;
    touch(&repo, "src/lib.rs")?;
    cargo_check(&repo, "schedule", "3", &["--workspace", "--lib", "--tests"])?;
    let consumer = captured(&repo)?;
    assert!(consumer.artifacts.iter().any(|artifact| {
        !artifact.fresh
            && !artifact.profile.test
            && artifact.target.name == "demo"
            && artifact
                .filenames
                .iter()
                .filter_map(|file| velnor_ci::cache_prune::artifact_hash(file))
                .all(|hash| producer.contains(hash))
    }));
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert!(
        metrics
            .invocations
            .iter()
            .flat_map(|inv| &inv.compilations)
            .any(|event| event.package == "other"
                && event.graph_coverage == GraphCoverage::NewUnit)
    );
    assert_waste(&metrics, "demo");
    assert!(velnor_ci::report::check(&[metrics]).is_err());

    let strict = report_schedule(&repo, "pull_request", "3", "2")?;
    assert_waste(&strict, "other");
    assert_eq!(waste(&strict).len(), 1, "{:?}", waste(&strict));
    Ok(())
}

#[test]
fn a_compile_in_an_unrestored_target_does_not_excuse_a_restored_one() -> ResultTest {
    let repo = demo_depends_on_other()?;
    cargo_check(&repo, "push", "2", &["--workspace"])?;
    save(&repo, "push", "2")?;
    restore(&repo, "push", "3")?;
    touch(&repo, "src/lib.rs")?;
    cargo_check(&repo, "push", "3", &["-p", "other", "--target-dir", "cold"])?;
    let mut warm = command(&repo, "push", "3");
    cargo_args(&repo, &mut warm, &toolchain_binary("cargo")?);
    check_args(&mut warm, &["--workspace"]);
    succeed(&mut warm)?;

    let metrics = report_schedule(&repo, "push", "3", "2")?;
    assert!(metrics.invocations.iter().any(|inv| {
        inv.restored_target_usable == Some(false)
            && inv
                .compilations
                .iter()
                .any(|event| event.package == "other")
    }));
    assert_waste(&metrics, "demo");
    Ok(())
}

#[test]
fn a_relinked_binary_does_not_excuse_a_rebuilt_dependent() -> ResultTest {
    let repo = demo_depends_on_other()?;
    repo.write_all(&[("other/src/main.rs", "fn main() {}\n")]);
    commit_workspace(&repo)?;
    cargo_build(&repo, "push", "2")?;
    save(&repo, "push", "2")?;
    restore(&repo, "push", "3")?;
    assert!(!repo.root().join("target/debug/other").exists());
    touch(&repo, "src/lib.rs")?;
    cargo_build(&repo, "push", "3")?;
    let rebuilt: Vec<_> = captured(&repo)?
        .artifacts
        .into_iter()
        .filter(|artifact| !artifact.fresh && artifact.target.name == "other")
        .map(|artifact| artifact.target.kind)
        .collect();
    assert_eq!(rebuilt, [["bin"]]);

    let metrics = report_schedule(&repo, "push", "3", "2")?;
    assert_waste(&metrics, "demo");
    Ok(())
}

fn cargo_build(repo: &Repo, event: &str, run: &str) -> ResultTest {
    let mut process = command(repo, event, run);
    prepare_cargo(repo, &mut process, &toolchain_binary("cargo")?)?;
    succeed(process.args([
        "build",
        "--workspace",
        "--locked",
        "--offline",
        "--message-format=json-render-diagnostics",
    ]))?;
    Ok(())
}
