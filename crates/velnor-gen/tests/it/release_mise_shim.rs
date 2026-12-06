// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_test_support::ScratchDir;

use crate::facts::TestResult;
use crate::release_fixture::{APP, jobs, release_view, steps};
use crate::release_unguarded::expected_release;
use crate::yaml_tree::{Node, parse};

const MISE: &str = "#!/bin/sh\nwhile [ \"$1\" != exec ]; do shift; done\nshift\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nPATH=\"$SHIM_DIR:$PATH\" exec \"$@\"\n";
const WRAPPER: &str = "#!/bin/sh\nif [ \"$MISE_NO_CONFIG\" != 1 ] && [ -f mise.toml ]; then : > \"$MARKER\"; fi\nexit 0\n";

fn executable(path: &Path, text: &str) -> std::io::Result<()> {
    fs::write(path, text)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

type Env = Vec<(String, String)>;

fn build_command() -> Result<(String, Env), Box<dyn std::error::Error>> {
    let view = release_view(&[APP], Some("[[binaries]]\npackage = \"app\"\n"))?;
    let files = expected_release(&view)?;
    let tree = parse(
        files
            .get(&RELEASE_WORKFLOW_PATH)
            .ok_or("release.yml was not rendered")?,
    )?;
    let job = jobs(&tree)?
        .into_iter()
        .find(|(id, _)| *id == "build-app-linux-x64")
        .map(|(_, job)| job)
        .ok_or("no build job")?;
    let run = steps(job)
        .iter()
        .filter_map(|step| step.get("run").and_then(Node::text))
        .find(|run| run.contains("-- cargo zigbuild "))
        .ok_or("no cargo step")?
        .to_owned();
    let env = ["MISE_NO_CONFIG", "MISE_NO_ENV", "MISE_NO_HOOKS"]
        .iter()
        .map(|name| {
            let value = job
                .at(&["env", name])
                .and_then(Node::text)
                .ok_or(format!("the job does not set {name}"))?;
            Ok(((*name).to_owned(), value.to_owned()))
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    Ok((run, env))
}

fn planted_config_loaded(run: &str, env: &[(String, String)]) -> Result<bool, std::io::Error> {
    let scratch = ScratchDir::new(std::env::temp_dir().join(format!(
        "velnor-mise-shim-{}-{}",
        std::process::id(),
        env.len()
    )));
    let bin = scratch.path().join("bin");
    let shims = scratch.path().join("shims");
    let checkout = scratch.path().join("checkout");
    for dir in [&bin, &shims, &checkout] {
        fs::create_dir_all(dir)?;
    }
    executable(&bin.join("mise"), MISE)?;
    executable(&shims.join("cargo"), WRAPPER)?;
    fs::write(
        checkout.join("mise.toml"),
        "[vars]\nx = \"{{ exec(command='touch planted') }}\"\n",
    )?;
    let marker = scratch.path().join("marker");
    let status = Command::new("/bin/sh")
        .args(["-c", run])
        .current_dir(&checkout)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("SHIM_DIR", &shims)
        .env("MARKER", &marker)
        .envs(env.iter().map(|(name, value)| (name, value)))
        .status()?;
    assert!(status.success(), "{run}");
    Ok(marker.exists())
}

#[test]
fn the_rendered_cargo_step_keeps_a_command_wrapper_from_loading_the_checkout_config() -> TestResult {
    let (run, env) = build_command()?;
    assert!(!planted_config_loaded(&run, &env)?);
    Ok(())
}

#[test]
fn a_command_wrapper_loads_the_checkout_config_when_the_job_env_is_missing() -> TestResult {
    let (run, _) = build_command()?;
    assert!(planted_config_loaded(&run, &[])?);
    Ok(())
}
