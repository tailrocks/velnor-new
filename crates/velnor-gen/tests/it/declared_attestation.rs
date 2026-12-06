// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::declared_fixture::{TestResult, job, refusal, rendered, workflow};
use crate::release_fixture::{steps, uses};
use crate::yaml_tree::Node;

const PROVENANCE: &str = "{ contents = \"read\", id-token = \"write\", attestations = \"write\" }";
const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const READ: &str = "{ contents = \"read\" }";

const CHECKOUT: &str = "[[workflow.job.step]]\nuses = \"checkout\"\n";
const MISE: &str = "[[workflow.job.step]]\nuses = \"mise\"\n";
const COMPOSITE: &str = "[[workflow.job.step]]\nuses = \"./qualification/actions/composite\"\n";
const DOWNLOAD: &str = "[[workflow.job.step]]\nuses = \"download-artifact\"\nwith = { name = \"assets\", path = \"target/release\" }\n";
const UPLOAD: &str = "[[workflow.job.step]]\nid = \"upload\"\nuses = \"upload-artifact\"\nwith = { name = \"assets\", path = \"target/release/app\" }\n";
const ATTEST: &str =
    "[[workflow.job.step]]\nuses = \"attest\"\nwith = { subject-path = \"target/release/app\" }\n";

fn run(command: &str) -> String {
    format!("[[workflow.job.step]]\nname = \"Build\"\nrun = '''{command}'''\n")
}

fn job_with(id: &str, permissions: &str, body: &str) -> String {
    format!("\n[[workflow.job]]\nid = \"{id}\"\npermissions = {permissions}\n{body}")
}

fn single_job(permissions: &str, body: &str) -> String {
    workflow("", "", &job_with("build", permissions, body))
}

#[test]
fn a_job_that_holds_provenance_write_and_runs_repository_code_is_refused() -> TestResult {
    let code = [
        ("", run("cargo build --locked")),
        ("", run("env CI=1 cargo build")),
        ("", run("./scripts/build.sh")),
        ("", run("mise exec -- cargo build --locked")),
        ("", run("mise run build")),
        ("", run("just build")),
        ("", run("npm run build")),
        ("", run("make assets")),
        ("", run("PATH=./scripts ls")),
        ("", run("env PATH=./scripts ls")),
        ("", run("echo ok > scripts/hook.sh")),
        ("", COMPOSITE.to_owned()),
        ("", MISE.to_owned()),
        ("helper = true\n", run("velnor-ci run -- cargo build --locked")),
        (
            "helper = true\n",
            "[[workflow.job.step]]\nhelper = \"validate-artifact-id\"\n".to_owned(),
        ),
    ];
    for scope in ["id-token", "attestations"] {
        let permissions = format!("{{ contents = \"read\", {scope} = \"write\" }}");
        for (keys, step) in &code {
            let body = format!("{keys}{CHECKOUT}{step}");
            refusal(&single_job(&permissions, &body))?;
            rendered(&single_job(READ, &body))?;
        }
    }
    let build = run("cargo build --locked");
    for body in [
        format!("{CHECKOUT}{build}{ATTEST}"),
        format!("{CHECKOUT}{ATTEST}{build}"),
    ] {
        refusal(&single_job(PROVENANCE, &body))?;
    }
    Ok(())
}

#[test]
fn a_pinned_action_outside_download_and_attest_is_refused_in_a_provenance_job() -> TestResult {
    let actions = [
        ("upload-artifact", "with = { path = \"dist\" }"),
        ("cache-restore", "with = { path = \"x\", key = \"k\" }"),
        ("github-script", "with = { script = \"console.log('one')\" }"),
        ("docker-build-push", "with = { push = \"false\" }"),
    ];
    for (action, with) in actions {
        let body = format!(
            "{CHECKOUT}[[workflow.job.step]]\nuses = \"{action}\"\n{with}\n"
        );
        refusal(&single_job(PROVENANCE, &body))?;
        rendered(&single_job(READ, &body))?;
    }
    refusal(&single_job(
        PROVENANCE,
        &format!("{CHECKOUT}{DOWNLOAD}{ATTEST}"),
    ))?;
    rendered(&single_job(READ, &format!("{CHECKOUT}{DOWNLOAD}")))?;
    Ok(())
}

#[test]
fn a_download_in_a_provenance_job_takes_a_relative_path_and_only_four_inputs() -> TestResult {
    let download = |with: &str| {
        format!("[[workflow.job.step]]\nuses = \"download-artifact\"\nwith = {with}\n")
    };
    let refused = [
        "{ name = \"assets\", path = \"../../_actions/actions/attest/x/dist\" }",
        "{ name = \"assets\", path = \"/tmp/dist\" }",
        "{ name = \"assets\", path = \"a/../b\" }",
        "{ name = \"assets\", path = \"~/dist\" }",
        "{ name = \"assets\", path = \"dist/${{ github.run_id }}\" }",
        "{ name = \"assets\", path = \"dist\", skip-decompress = \"true\" }",
    ];
    for with in refused {
        refusal(&single_job(
            PROVENANCE,
            &format!("{}{ATTEST}", download(with)),
        ))?;
        rendered(&single_job(READ, &download(with)))?;
    }
    let accepted = [
        "{ name = \"assets\" }",
        "{ name = \"assets\", path = \"dist/out\" }",
        "{ pattern = \"assets-*\", merge-multiple = \"true\", path = \"dist\" }",
    ];
    for with in accepted {
        rendered(&single_job(
            PROVENANCE,
            &format!("{}{ATTEST}", download(with)),
        ))?;
    }
    Ok(())
}

#[test]
fn a_provenance_job_has_no_container_and_calls_only_a_declared_workflow() -> TestResult {
    let container = format!("\n[workflow.job.container]\nimage = \"redis:7@{DIGEST}\"\n");
    let bodies = [
        format!("{container}{DOWNLOAD}{ATTEST}"),
        "uses = \"./.github/workflows/hand-written.yml\"\n".to_owned(),
        format!("uses = \"tailrocks/velnor-new/.github/workflows/x.yml@{SHA}\"\n"),
    ];
    for body in &bodies {
        refusal(&single_job(PROVENANCE, body))?;
    }
    for body in &bodies[1..] {
        rendered(&single_job(READ, body))?;
    }
    rendered(&single_job(
        READ,
        &format!("{container}{}", run("echo ok")),
    ))?;
    Ok(())
}

#[test]
fn environment_cannot_redirect_the_commands_of_a_provenance_job() -> TestResult {
    let sums = run("sha256sum target/release/app");
    let sums_with_path = sums.replace("run = ", "env = { PATH = \"bin:/usr/bin\" }\nrun = ");
    let attest_with_options = ATTEST.replace(
        "with = ",
        "env = { NODE_OPTIONS = \"--require ./hook.js\" }\nwith = ",
    );
    let bodies = [
        format!("env = {{ BASH_ENV = \"scripts/hook.sh\" }}\n{DOWNLOAD}{sums}{ATTEST}"),
        format!("{DOWNLOAD}{sums_with_path}{ATTEST}"),
        format!("{DOWNLOAD}{sums}{attest_with_options}"),
    ];
    for body in &bodies {
        refusal(&single_job(PROVENANCE, body))?;
    }
    rendered(&single_job(PROVENANCE, &format!("{DOWNLOAD}{sums}{ATTEST}")))?;
    Ok(())
}

#[test]
fn a_job_that_attests_and_runs_only_plain_commands_is_accepted() -> TestResult {
    rendered(&single_job(PROVENANCE, &format!("{DOWNLOAD}{ATTEST}")))?;
    let plain = [
        run("test -s target/release/app"),
        run("sha256sum target/release/app"),
    ]
    .concat();
    rendered(&single_job(PROVENANCE, &format!("{DOWNLOAD}{plain}{ATTEST}")))?;
    Ok(())
}

#[test]
fn a_build_job_and_an_attest_job_render_with_the_scopes_only_on_the_attest_job() -> TestResult {
    let build = format!(
        "{CHECKOUT}{}{UPLOAD}",
        run("cargo build --release --locked")
    );
    let attest = job_with(
        "attest",
        PROVENANCE,
        &format!("needs = [\"build\"]\n{DOWNLOAD}{ATTEST}"),
    );
    let config = workflow(
        "",
        "",
        &format!("{}{attest}", job_with("build", READ, &build)),
    );
    let tree = rendered(&config)?;
    let build = job(&tree, "build")?;
    let attest = job(&tree, "attest")?;
    assert!(build.at(&["permissions", "id-token"]).is_none());
    assert!(build.at(&["permissions", "attestations"]).is_none());
    assert_eq!(
        attest.at(&["permissions", "id-token"]).and_then(Node::text),
        Some("write")
    );
    assert_eq!(
        attest
            .at(&["permissions", "attestations"])
            .and_then(Node::text),
        Some("write")
    );
    assert!(steps(attest).iter().all(|step| step.get("run").is_none()));
    assert!(
        steps(attest)
            .iter()
            .filter_map(uses)
            .any(|name| name.starts_with("actions/attest-build-provenance@"))
    );
    Ok(())
}
