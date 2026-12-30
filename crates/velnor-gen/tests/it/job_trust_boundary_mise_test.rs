// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary_mise::{is_mise_action, mise_reads_repository_config};
use crate::job_trust_boundary_probe::{findings, golden, insert, names, step};

const PIN: &str = "jdx/mise-action@409a78585f16b1cb5a75497118d8054c35839b01";

fn mise(with: Value, env: Value) -> Value {
    let mut step = json!({"name": "Install mise", "uses": PIN});
    step["with"] = with;
    if !env.is_null() {
        step["env"] = env;
    }
    step
}

#[test]
fn an_unisolated_mise_step_after_a_checkout_makes_the_token_steps_after_it_violations() -> TestResult {
    for (sample, job, expected) in [
        ("release-bin-attest", "verify-app", vec!["Verify the build provenance of app-x86_64-unknown-linux-musl.tar.gz", "Verify the build provenance of SHA256SUMS"]),
        ("release-bin-app-slug", "verify-family", vec!["Verify the build provenance of app-x86_64-unknown-linux-musl.tar.gz", "Verify the build provenance of SHA256SUMS"]),
    ] {
        let base = golden(sample, "release.yml")?;
        assert!(
            findings(&base)?.every().iter().all(|line| !line.starts_with(job)),
            "{job}: the golden has no checkout and no violation"
        );
        let build = golden("release-bin", "release.yml")?;
        let checkout = step(&build, "build-app-linux-arm64", "Check out")?;
        let mut install = step(&build, "build-app-linux-arm64", "Install mise")?;
        if let Some(with) = install["with"].as_object_mut() {
            with.retain(|key, _| matches!(key.as_str(), "version" | "sha256" | "cache"));
        }
        let mut workflow = base.clone();
        insert(&mut workflow, job, 0, checkout.clone())?;
        insert(&mut workflow, job, 1, install.clone())?;
        let found = findings(&workflow)?.token;
        for name in &expected {
            assert!(
                names(&found, job, name),
                "{job}: {name} must follow repository code: {found:?}"
            );
        }
        let mut late = base;
        insert(&mut late, job, 0, install)?;
        let end = late["jobs"][job]["steps"].as_array().map_or(0, Vec::len);
        insert(&mut late, job, end, checkout)?;
        assert!(
            findings(&late)?.every().iter().all(|line| !line.starts_with(job)),
            "{job}: a checkout after the mise step leaves it plumbing"
        );
    }
    Ok(())
}

#[test]
fn the_isolation_of_the_mise_action_is_a_value_rule() {
    let temp = "${{ runner.temp }}";
    let reads = |label: &str, step: Value| assert!(mise_reads_repository_config(&step), "{label} must read the repository config");
    let isolated = |label: &str, step: Value| assert!(!mise_reads_repository_config(&step), "{label} must not read the repository config");
    reads("no inputs", mise(json!({"version": "2026.11.10"}), Value::Null));
    reads("install false alone", mise(json!({"install": false}), Value::Null));
    reads("env false alone", mise(json!({"env": false}), Value::Null));
    reads("install true and env false", mise(json!({"install": "true", "env": false}), Value::Null));
    reads("the workspace", mise(json!({"working_directory": "${{ github.workspace }}"}), Value::Null));
    reads("a dot", mise(json!({"working_directory": "."}), Value::Null));
    reads("a parent segment", mise(json!({"working_directory": format!("{temp}/../x")}), Value::Null));
    reads("a sibling prefix of runner.temp", mise(json!({"working_directory": format!("{temp}x")}), Value::Null));
    reads("MISE_NO_CONFIG 0", mise(json!({}), json!({"MISE_NO_CONFIG": "0"})));
    reads("an upper-case spelling", json!({"uses": "jdx/MISE-action@409a78585f16b1cb5a75497118d8054c35839b01", "with": {}}));
    isolated("runner.temp", mise(json!({"working_directory": temp}), Value::Null));
    isolated("under runner.temp", mise(json!({"working_directory": format!("{temp}/x")}), Value::Null));
    isolated("MISE_NO_CONFIG 1 in the step env", mise(json!({}), json!({"MISE_NO_CONFIG": "1"})));
    reads("install false and env false: the action still runs mise ls in the working directory", mise(json!({"install": false, "env": false}), Value::Null));
    reads("the strings false and false", mise(json!({"install": "false", "env": "false"}), Value::Null));
    reads("install_dir is not the working directory the predicate trusts", mise(json!({"install_dir": temp}), Value::Null));
}

#[test]
fn the_action_is_recognised_in_every_spelling_and_other_actions_are_not() {
    for uses in ["jdx/mise-action@a", "jdx/MISE-action@a", " jdx/mise-action@a ", "JDX/Mise-Action@a"] {
        assert!(is_mise_action(&json!({"uses": uses})), "{uses}");
    }
    for uses in ["jdx/mise-action-extra@a", "actions/checkout@a", "./jdx/mise-action"] {
        assert!(!is_mise_action(&json!({"uses": uses})), "{uses}");
    }
    assert!(!is_mise_action(&json!({"run": "jdx/mise-action"})));
}

#[test]
fn the_upper_case_spelling_stays_code_after_a_checkout_isolated_or_not() -> TestResult {
    let build = golden("release-bin", "release.yml")?;
    let checkout = step(&build, "build-app-linux-arm64", "Check out")?;
    let install = step(&build, "build-app-linux-arm64", "Install mise")?;
    for isolated in [false, true] {
        let mut workflow = golden("release-bin-attest", "release.yml")?;
        insert(&mut workflow, "verify-app", 0, checkout.clone())?;
        let mut mise_step = install.clone();
        mise_step["uses"] = json!("jdx/MISE-action@409a78585f16b1cb5a75497118d8054c35839b01");
        if isolated {
            mise_step["with"]["working_directory"] = json!("${{ runner.temp }}");
        }
        insert(&mut workflow, "verify-app", 1, mise_step)?;
        let found = findings(&workflow)?.token;
        assert!(
            names(
                &found,
                "verify-app",
                "Verify the build provenance of SHA256SUMS"
            ),
            "isolated={isolated}: fails closed on the unlisted spelling: {found:?}"
        );
    }
    Ok(())
}

fn marker_run(repository: &std::path::Path, args: &[&str], cwd: &std::path::Path, extra: &[(&str, &str)]) -> Result<(bool, bool), Box<dyn std::error::Error>> {
    for marker in ["marker-vars", "marker-source"] {
        fs::remove_file(repository.join(marker)).ok();
    }
    let home = repository.join("home");
    let mise = std::env::var_os("VELNOR_ORACLE_MISE").ok_or("VELNOR_ORACLE_MISE must name the mise binary")?;
    let mut command = Command::new(mise);
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("MISE_DATA_DIR", home.join("data"))
        .env("MISE_CACHE_DIR", home.join("cache"))
        .env("MISE_STATE_DIR", home.join("state"))
        .env("MISE_CONFIG_DIR", home.join("config"))
        .env("MISE_TRUSTED_CONFIG_PATHS", repository)
        .env("MISE_YES", "1")
        .env("CI", "true");
    for (name, value) in extra {
        command.env(name, value);
    }
    let output = command.output()?;
    assert!(output.status.success(), "mise {args:?}: {}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    Ok((repository.join("marker-vars").exists(), repository.join("marker-source").exists()))
}

#[test]
#[ignore = "needs a real mise in VELNOR_ORACLE_MISE"]
fn the_oracle_mise_runs_repository_config_only_where_the_predicate_says_it_reads_it() -> TestResult {
    let scratch = crate::job_trust_boundary_scan::Scratch::new("mise-oracle")?;
    let repository = scratch.0.join("repository");
    let outside = scratch.0.join("outside");
    fs::create_dir_all(&repository)?;
    fs::create_dir_all(&outside)?;
    fs::write(repository.join("mise.toml"), format!("[vars]\nprobe = \"{{{{ exec(command='touch {0}/marker-vars') }}}}\"\n\n[env]\n_.source = \"source.sh\"\n", repository.display()))?;
    fs::write(repository.join("source.sh"), format!("touch {}/marker-source\n", repository.display()))?;
    assert_eq!(marker_run(&repository, &["env", "--json"], &repository, &[])?, (true, true), "default env: vars and source run");
    assert_eq!(marker_run(&repository, &["env", "--json"], &repository, &[("MISE_NO_CONFIG", "1")])?, (false, false), "MISE_NO_CONFIG=1");
    assert_eq!(marker_run(&repository, &["env", "--json"], &outside, &[])?, (false, false), "a working directory outside the repository, with the repository trusted");
    assert_eq!(marker_run(&repository, &["ls", "--json", "--current"], &repository, &[])?, (true, true), "the unconditional listing of the action (setToolVersionOutputs) reads the config");
    assert_eq!(marker_run(&repository, &["ls", "--json", "--current"], &repository, &[("MISE_NO_CONFIG", "1")])?, (false, false), "the listing under MISE_NO_CONFIG=1");
    assert_eq!(marker_run(&repository, &["ls", "--json", "--current"], &outside, &[])?, (false, false), "the listing in a working directory outside the repository");
    assert_eq!(marker_run(&repository, &["--version"], &repository, &[])?, (false, false), "--version");
    Ok(())
}
