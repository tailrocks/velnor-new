// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::declared_fixture::{TestResult, job, refusal, rendered, workflow};
use crate::release_fixture::{steps, uses};
use crate::yaml_tree::Node;

const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const PROVENANCE: &str = "{ contents = \"read\", id-token = \"write\", attestations = \"write\" }";
const READ: &str = "{ contents = \"read\" }";

const CHECKOUT: &str = "[[workflow.job.step]]\nuses = \"checkout\"\n";
const DOWNLOAD: &str = "[[workflow.job.step]]\nuses = \"download-artifact\"\nwith = { name = \"assets\", path = \"target/release\" }\n";
const UPLOAD: &str = "[[workflow.job.step]]\nid = \"upload\"\nuses = \"upload-artifact\"\nwith = { name = \"assets\", path = \"target/release/app\" }\n";
const ATTEST: &str =
    "[[workflow.job.step]]\nuses = \"attest\"\nwith = { subject-path = \"target/release/app\" }\n";

fn run(command: &str) -> String {
    format!("[[workflow.job.step]]\nname = \"Build\"\nrun = '''{command}'''\n")
}

fn download(with: &str) -> String {
    format!("[[workflow.job.step]]\nuses = \"download-artifact\"\nwith = {with}\n")
}

fn job_with(id: &str, permissions: &str, body: &str) -> String {
    format!("\n[[workflow.job]]\nid = \"{id}\"\npermissions = {permissions}\n{body}")
}

fn single_job(permissions: &str, body: &str) -> String {
    workflow("", "", &job_with("build", permissions, body))
}

fn refused_with_both_scopes(body: &str) -> TestResult {
    for scope in ["id-token", "attestations"] {
        let permissions = format!("{{ contents = \"read\", {scope} = \"write\" }}");
        refusal(&single_job(&permissions, body))?;
    }
    Ok(())
}

#[test]
fn a_provenance_job_has_no_run_step() -> TestResult {
    for command in [
        "cargo build --locked",
        "./scripts/build.sh",
        "mise exec -- cargo build --locked",
        "test -v x",
        "echo ok",
        "sha256sum target/release/app",
    ] {
        let body = format!("{DOWNLOAD}{}", run(command));
        refused_with_both_scopes(&body)?;
        rendered(&single_job(READ, &body))?;
    }
    Ok(())
}

#[test]
fn a_provenance_job_has_no_helper_service_or_container() -> TestResult {
    let container = format!("\n[workflow.job.container]\nimage = \"redis:7@{DIGEST}\"\n");
    let service = format!(
        "\n[[workflow.job.service]]\nname = \"redis\"\nimage = \"redis@{DIGEST}\"\nports = [\"6379:6379\"]\noptions = \"--health-cmd \\\"redis-cli ping\\\"\"\n"
    );
    let bodies = [
        format!("helper = true\n{DOWNLOAD}"),
        format!("{container}{DOWNLOAD}"),
        format!("{DOWNLOAD}{service}"),
    ];
    for body in &bodies {
        refused_with_both_scopes(body)?;
        rendered(&single_job(READ, body))?;
    }
    Ok(())
}

#[test]
fn a_provenance_job_runs_on_a_hosted_runner() -> TestResult {
    let body = format!("{DOWNLOAD}{ATTEST}");
    let self_hosted = workflow(
        "runner = \"velnor-linux-x64\"\nfork_runner = \"ubuntu-26.04\"",
        "",
        &job_with("build", PROVENANCE, &body),
    );
    refusal(&self_hosted)?;
    let read_only = workflow(
        "runner = \"velnor-linux-x64\"\nfork_runner = \"ubuntu-26.04\"",
        "",
        &job_with("build", READ, DOWNLOAD),
    );
    rendered(&read_only)?;
    Ok(())
}

#[test]
fn a_provenance_job_sets_no_env_and_calls_only_a_declared_workflow() -> TestResult {
    let sums = run("sha256sum x");
    let attest_with_options = ATTEST.replace(
        "with = ",
        "env = { NODE_OPTIONS = \"--require ./hook.js\" }\nwith = ",
    );
    let bodies = [
        format!("env = {{ BASH_ENV = \"scripts/hook.sh\" }}\n{DOWNLOAD}{ATTEST}"),
        format!("{DOWNLOAD}{attest_with_options}"),
        "uses = \"./.github/workflows/hand-written.yml\"\n".to_owned(),
        format!("uses = \"tailrocks/velnor-new/.github/workflows/x.yml@{SHA}\"\n"),
    ];
    for body in &bodies {
        refusal(&single_job(PROVENANCE, body))?;
    }
    rendered(&single_job(READ, &format!("{DOWNLOAD}{sums}")))?;
    for body in &bodies[2..] {
        rendered(&single_job(READ, body))?;
    }
    Ok(())
}

#[test]
fn a_provenance_job_uses_only_download_artifact_and_attest() -> TestResult {
    let actions = [
        ("checkout", ""),
        ("upload-artifact", "with = { path = \"dist\" }"),
        ("cache-restore", "with = { path = \"x\", key = \"k\" }"),
        (
            "github-script",
            "with = { script = \"console.log('one')\" }",
        ),
        ("docker-build-push", "with = { push = \"false\" }"),
        ("mise", ""),
    ];
    for (action, with) in actions {
        let step = format!("[[workflow.job.step]]\nuses = \"{action}\"\n{with}\n");
        let body = format!("{CHECKOUT}{step}");
        refused_with_both_scopes(&body)?;
        rendered(&single_job(READ, &body))?;
    }
    Ok(())
}

#[test]
fn a_download_in_a_provenance_job_takes_an_exact_name_and_a_plain_path_only() -> TestResult {
    let refused = [
        "{ name = \"assets\", path = \"../../_actions/actions/attest/x/dist\" }",
        "{ name = \"assets\", path = \"/tmp/dist\" }",
        "{ name = \"assets\", path = \"a/../b\" }",
        "{ name = \"assets\", path = \"./dist\" }",
        "{ name = \"assets\", path = \"~/dist\" }",
        "{ name = \"assets\", path = \" /home/runner/work/_actions/actions/attest/x\" }",
        "{ name = \"assets\", path = \"dist \" }",
        "{ name = \"assets\", path = \"dist\\u00a0out\" }",
        "{ name = \"assets\", path = \"dist/${{ github.run_id }}\" }",
        "{ name = \"as\\u0085sets\", path = \"dist\" }",
        "{ name = \"assets\", path = \"dist\", skip-decompress = \"true\" }",
        "{ pattern = \"assets-*\", merge-multiple = \"true\", path = \"dist\" }",
        "{ pattern = \"assets-*\", path = \"dist\" }",
        "{ name = \"assets\", merge-multiple = \"true\", path = \"dist\" }",
        "{ name = \"assets\", merge-multiple = \"false\", path = \"dist\" }",
        "{ name = \"assets\", pattern = \"assets-*\", path = \"dist\" }",
        "{ name = \"assets\" }",
        "{ path = \"dist\" }",
    ];
    for with in refused {
        refused_with_both_scopes(&download(with))?;
    }
    let accepted = [
        "{ name = \"assets\", path = \"dist\" }",
        "{ name = \"assets\", path = \"dist/out_1.2-x\" }",
    ];
    for with in accepted {
        rendered(&single_job(
            PROVENANCE,
            &format!("{}{ATTEST}", download(with)),
        ))?;
    }
    Ok(())
}

fn case_config(on: &str, permissions: &str, steps: &str) -> String {
    format!(
        "[[workflow]]\nfile = \"checks\"\nname = \"CI\"\nrunner = \"ubuntu-26.04\"\nhosted = true\nfork_runner = \"ubuntu-26.04\"\nhosted_runner = \"ubuntu-26.04\"\nscale_set_runner = \"ubuntu-26.04-scale-set\"\n\n[workflow.on]\n{on}\n[workflow.on.workflow_dispatch]\n\n[[workflow.on.workflow_dispatch.input]]\nname = \"mode\"\ntype = \"choice\"\ndefault = \"both\"\noptions = [\"both\", \"oidc\"]\n\n[[workflow.case]]\nid = \"oidc\"\ntitle = \"OIDC\"\ntimeout_minutes = 5\npermissions = {permissions}\n\n{steps}"
    )
}

#[test]
fn every_case_is_confined_like_a_declared_job_except_the_exact_oidc_probe() -> TestResult {
    let code = "[[workflow.case.step]]\nuses = \"checkout\"\n\n[[workflow.case.step]]\nname = \"Check\"\nrun = \"echo ok\"\n";
    let probe = "[[workflow.case.step]]\nname = \"Probe\"\nrun = '''test -n \"$ACTIONS_ID_TOKEN_REQUEST_URL\"'''\n";
    let near_probe = "[[workflow.case.step]]\nname = \"Probe\"\nrun = '''test -n \"$ACTIONS_ID_TOKEN_REQUEST_TOKEN\"'''\n";
    for on in ["", "workflow_call = true\n"] {
        refusal(&case_config(on, PROVENANCE, code))?;
        refusal(&case_config(on, PROVENANCE, near_probe))?;
        rendered(&case_config(on, READ, code))?;
        rendered(&case_config(on, PROVENANCE, probe))?;
    }
    Ok(())
}

#[test]
fn an_interpolated_value_of_a_provenance_job_holds_no_control_character() -> TestResult {
    let attest = |value: &str| {
        format!(
            "{DOWNLOAD}[[workflow.job.step]]\nuses = \"attest\"\nwith = {{ subject-path = \"{value}\" }}\n"
        )
    };
    for value in [
        "dist/${{ github.run_id }}\\n\\r  env:\\r    LD_PRELOAD: x",
        "dist/${{ github.run_id }}\\r",
        "dist/${{ github.run_id }}\\u0085",
        "dist/${{ github.run_id }}\\u2028",
    ] {
        refusal(&single_job(PROVENANCE, &attest(value)))?;
    }
    rendered(&single_job(
        PROVENANCE,
        &attest("dist/${{ github.run_id }}"),
    ))?;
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
