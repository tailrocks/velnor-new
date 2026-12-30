// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use crate::release_fixture::{
    APP, RELEASE_HELPER_FLOOR, TOOLS, TWO_BINARIES, jobs, render, render_pinned, steps, uses,
};
use crate::release_yml_binaries::{job, permissions};
use crate::yaml_tree::Node;

type TestResult = Result<(), Box<dyn Error>>;

const ATTEST: &str = "actions/attest-build-provenance";

fn attested() -> String {
    TWO_BINARIES.replacen(
        "package = \"app\"\n",
        "package = \"app\"\nattest = true\n",
        1,
    )
}

fn attest_steps(job: &Node) -> Vec<&Node> {
    steps(job)
        .iter()
        .filter(|step| uses(step).is_some_and(|u| u.starts_with(ATTEST)))
        .collect()
}

#[test]
fn attest_true_adds_a_pinned_provenance_step_over_the_assets_and_checksums_in_that_job_only()
-> TestResult {
    let (_, tree) = render(&[APP, TOOLS], Some(&attested()))?;
    assert_eq!(tree.get("permissions"), Some(&Node::Map(Vec::new())));
    let sums = job(&tree, "sums-app")?;
    assert_eq!(
        permissions(sums),
        [
            ("attestations".to_owned(), "write".to_owned()),
            ("id-token".to_owned(), "write".to_owned())
        ]
    );
    let found = attest_steps(sums);
    assert_eq!(found.len(), 1);
    let reference = uses(found[0]).ok_or("no uses")?;
    let (_, sha) = reference.split_once('@').ok_or("unpinned")?;
    assert!(sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
    let subjects = found[0]
        .at(&["with", "subject-path"])
        .and_then(Node::text)
        .ok_or("no subject-path")?;
    assert_eq!(subjects, "dist/*");
    let upload = steps(sums)
        .iter()
        .position(|step| uses(step).is_some_and(|u| u.starts_with("actions/upload-artifact@")))
        .ok_or("no upload")?;
    let attest = steps(sums)
        .iter()
        .position(|step| uses(step).is_some_and(|u| u.starts_with(ATTEST)))
        .ok_or("no attest")?;
    assert!(attest < upload);
    for (id, other) in jobs(&tree)? {
        if id != "sums-app" {
            assert!(attest_steps(other).is_empty(), "{id}");
            assert!(
                permissions(other)
                    .iter()
                    .all(|(scope, access)| scope != "id-token"
                        && (scope != "attestations" || (id == "verify-app" && access == "read"))),
                "{id}"
            );
        }
    }
    Ok(())
}

#[test]
fn attest_false_or_absent_leaves_the_workflow_unchanged() -> TestResult {
    let (plain, _) = render_pinned(&[APP, TOOLS], Some(TWO_BINARIES), RELEASE_HELPER_FLOOR)?;
    let explicit = TWO_BINARIES.replacen(
        "package = \"app\"\n",
        "package = \"app\"\nattest = false\n",
        1,
    );
    let (off, tree) = render_pinned(&[APP, TOOLS], Some(&explicit), RELEASE_HELPER_FLOOR)?;
    assert_eq!(plain, off);
    assert!(!plain.contains("attest"));
    assert!(!plain.contains("id-token"));
    assert_eq!(
        job(&tree, "sums-app")?.get("permissions"),
        Some(&Node::Map(Vec::new()))
    );
    Ok(())
}

#[test]
fn attest_true_verifies_every_asset_with_a_pinned_gh_before_publish_and_fails_closed() -> TestResult
{
    let (_, tree) = render(&[APP, TOOLS], Some(&attested()))?;
    let verify = job(&tree, "verify-app")?;
    let all = steps(verify);
    let run_of = |step: &Node| step.get("run").and_then(Node::text).map(str::to_owned);
    let verifying: Vec<usize> = (0..all.len())
        .filter(|i| run_of(&all[*i]).is_some_and(|r| r.contains("attestation verify")))
        .collect();
    assert_eq!(verifying.len(), 4);
    let commands: Vec<String> = verifying.iter().filter_map(|i| run_of(&all[*i])).collect();
    for subject in [
        "dist/app-x86_64-unknown-linux-musl.tar.gz",
        "dist/SHA256SUMS",
    ] {
        assert!(
            commands.iter().any(|c| c.contains(subject)),
            "{subject} is not verified"
        );
    }
    for run in &commands {
        assert!(!run.contains("||") && !run.contains("; true"));
        for flag in [
            "--repo \"$GITHUB_REPOSITORY\"",
            "--source-digest \"$GITHUB_SHA\"",
            "--source-ref \"$GITHUB_REF\"",
            "--signer-workflow \"$GITHUB_REPOSITORY/.github/workflows/release.yml\"",
            "--signer-digest \"$GITHUB_SHA\"",
            "--deny-self-hosted-runners",
        ] {
            assert!(run.contains(flag), "{flag}");
        }
        assert!(run.starts_with("\"$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh\" attestation verify "));
    }
    for (id, other) in jobs(&tree)? {
        if id != "verify-app" {
            assert!(
                permissions(other)
                    .iter()
                    .all(|(scope, _)| scope != "attestations" || id == "sums-app"),
                "{id}"
            );
        }
    }
    Ok(())
}

#[test]
fn attest_off_publish_job_has_no_verification() -> TestResult {
    let (plain, tree) = render(&[APP, TOOLS], Some(TWO_BINARIES))?;
    assert!(!plain.contains("attestation verify"));
    assert_eq!(
        permissions(job(&tree, "publish-app")?),
        [("contents".to_owned(), "write".to_owned())]
    );
    Ok(())
}

#[test]
fn attest_with_a_versioned_asset_name_quotes_and_binds_the_version_in_every_verification()
-> TestResult {
    let toml = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\nattest = true\nasset_name = \"{{ bin }}-{{ version }}-{{ target }}\"\n";
    let (_, tree) = render(&[APP], Some(toml))?;
    let verify = job(&tree, "verify-app")?;
    let all = steps(verify);
    let verifying: Vec<&Node> = all
        .iter()
        .filter(|step| {
            step.get("run")
                .and_then(Node::text)
                .is_some_and(|run| run.contains("attestation verify"))
        })
        .collect();
    assert_eq!(verifying.len(), 3, "two archives and SHA256SUMS");
    let commands: Vec<&str> = verifying
        .iter()
        .filter_map(|step| step.get("run").and_then(Node::text))
        .collect();
    for subject in [
        "\"dist/app-${VERSION}-x86_64-unknown-linux-musl.tar.gz\"",
        "\"dist/app-${VERSION}-aarch64-apple-darwin.tar.gz\"",
        "\"dist/SHA256SUMS\"",
    ] {
        assert!(
            commands
                .iter()
                .any(|run| run.contains(&format!("verify {subject} --repo"))),
            "{subject} is not verified in {commands:?}"
        );
    }
    for step in &verifying {
        let versioned = step
            .get("run")
            .and_then(Node::text)
            .is_some_and(|run| run.contains("${VERSION}"));
        assert_eq!(
            step.at(&["env", "VERSION"]).and_then(Node::text),
            versioned.then_some("${{ steps.version.outputs.version }}")
        );
    }
    let reader = all
        .iter()
        .position(|step| step.get("id").and_then(Node::text) == Some("version"))
        .ok_or("no version step")?;
    let first = all
        .iter()
        .position(|step| {
            step.get("run")
                .and_then(Node::text)
                .is_some_and(|run| run.contains("attestation verify"))
        })
        .ok_or("no verify")?;
    assert!(reader < first, "the version is read before it is used");
    Ok(())
}

#[test]
fn attest_with_a_raw_binary_verifies_the_executable_and_its_sidecars() -> TestResult {
    let toml = "[[binaries]]\npackage = \"app\"\nformat = \"raw\"\nattest = true\n";
    let (_, tree) = render(&[APP], Some(toml))?;
    let verified: String = steps(job(&tree, "verify-app")?)
        .iter()
        .filter_map(|step| step.get("run").and_then(Node::text))
        .filter(|run| run.contains("attestation verify"))
        .collect::<Vec<_>>()
        .join("\n");
    for subject in [
        "dist/app-linux-x64 ",
        "dist/app-linux-x64.sha256 ",
        "dist/app-linux-x64.provenance.json ",
        "dist/SHA256SUMS ",
    ] {
        assert!(verified.contains(subject), "{subject} is not verified");
    }
    Ok(())
}

fn runs_of(job: &Node) -> Vec<String> {
    steps(job)
        .iter()
        .filter_map(|step| step.get("run").and_then(Node::text).map(str::to_owned))
        .collect()
}

#[test]
fn verify_runs_in_its_own_job_with_attestations_read_only() -> TestResult {
    let (_, tree) = render(&[APP, TOOLS], Some(&attested()))?;
    let verify = job(&tree, "verify-app")?;
    assert_eq!(
        permissions(verify),
        [("attestations".to_owned(), "read".to_owned())]
    );
    let verifying = runs_of(verify)
        .iter()
        .filter(|run| run.contains("attestation verify"))
        .count();
    assert_eq!(verifying, 4);
    let publish = job(&tree, "publish-app")?;
    for run in runs_of(publish) {
        assert!(!run.contains("attestation verify"), "{run}");
        assert!(!run.contains("exec gh@"), "{run}");
        assert!(!run.contains("mise"), "{run}");
    }
    for step in steps(publish) {
        assert!(
            uses(step).is_none_or(|u| !u.contains("mise")),
            "{:?}",
            uses(step)
        );
        let name = step.get("name").and_then(Node::text).unwrap_or_default();
        assert!(!name.contains("gh@") && !name.contains("Verify"), "{name}");
    }
    Ok(())
}

#[test]
fn publish_needs_verify_and_holds_only_contents_write() -> TestResult {
    let (_, tree) = render(&[APP, TOOLS], Some(&attested()))?;
    let publish = job(&tree, "publish-app")?;
    assert_eq!(
        publish.get("needs").ok_or("no needs")?.texts(),
        ["gate", "tag", "verify-app"]
    );
    assert_eq!(
        permissions(publish),
        [("contents".to_owned(), "write".to_owned())]
    );
    let verify = job(&tree, "verify-app")?;
    assert_eq!(
        verify.get("needs").ok_or("no needs")?.texts(),
        ["gate", "tag", "sums-app"]
    );
    assert_eq!(publish.get("if"), verify.get("if"));
    Ok(())
}

#[test]
fn every_verification_run_is_one_plain_command() -> TestResult {
    let (_, tree) = render(&[APP, TOOLS], Some(&attested()))?;
    let runs = runs_of(job(&tree, "verify-app")?);
    assert_eq!(runs.len(), 8);
    for run in runs {
        assert!(
            !run.contains(['\n', ';', '|', '&']) && !run.contains("${{"),
            "{run}"
        );
    }
    Ok(())
}

#[test]
fn verification_downloads_checks_unpacks_and_runs_the_pinned_gh() -> TestResult {
    let (_, tree) = render(&[APP, TOOLS], Some(&attested()))?;
    let verify = job(&tree, "verify-app")?;
    let all = steps(verify);
    let run_of = |step: &Node| step.get("run").and_then(Node::text).map(str::to_owned);
    let named = |name: &str| -> Result<usize, Box<dyn Error>> {
        all.iter()
            .position(|step| step.get("name").and_then(Node::text) == Some(name))
            .ok_or_else(|| format!("no step {name}").into())
    };
    let download = named("Download gh")?;
    let write = named("Write the gh digest")?;
    let digest = named("Verify the gh digest")?;
    let unpack = named("Unpack gh")?;
    let first_verify = all
        .iter()
        .position(|step| {
            step.get("name")
                .and_then(Node::text)
                .is_some_and(|name| name.starts_with("Verify the build provenance of "))
        })
        .ok_or("no verification step")?;
    assert!(
        download < write && write < digest && digest < unpack && unpack < first_verify,
        "{download} {write} {digest} {unpack} {first_verify}"
    );
    for name in [
        "Download gh",
        "Write the gh digest",
        "Verify the gh digest",
        "Unpack gh",
    ] {
        assert_eq!(
            all.iter()
                .filter(|step| step.get("name").and_then(Node::text) == Some(name))
                .count(),
            1,
            "{name}"
        );
    }
    let download_run = all[download].get("run").and_then(Node::text).ok_or("no download")?;
    assert!(
        download_run.contains(
            "https://github.com/cli/cli/releases/download/v2.104.0/gh_2.104.0_linux_amd64.tar.gz"
        ),
        "{download_run}"
    );
    let write_run = all[write].get("run").and_then(Node::text).ok_or("no write")?;
    assert!(
        write_run.contains("98cb101ad87dbbd3f6b2f2bfcbd43197ccd07643140121d8a9cfaa91eadbc24e")
            && write_run.contains("\"$RUNNER_TEMP/gh.sha256\""),
        "{write_run}"
    );
    assert_eq!(
        all[digest].get("run").and_then(Node::text),
        Some("sha256sum --check \"$RUNNER_TEMP/gh.sha256\"")
    );
    let unpack_run = all[unpack].get("run").and_then(Node::text).ok_or("no unpack")?;
    assert!(unpack_run.contains("gh_2.104.0_linux_amd64/bin/gh"), "{unpack_run}");
    let verify_run = run_of(&all[first_verify]).ok_or("no verify command")?;
    assert!(
        verify_run.starts_with(
            "\"$RUNNER_TEMP/gh_2.104.0_linux_amd64/bin/gh\" attestation verify "
        ),
        "{verify_run}"
    );
    for step in [&all[download], &all[write], &all[digest], &all[unpack]] {
        assert!(step.get("env").is_none(), "{step:?}");
    }
    for step in all {
        let run = run_of(step).unwrap_or_default();
        assert!(!run.contains("mise") && !run.contains("gh@"), "{run}");
        assert!(
            uses(step).is_none_or(|uses| !uses.contains("mise")),
            "{:?}",
            uses(step)
        );
    }
    Ok(())
}
