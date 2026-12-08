use std::process::Command;

use super::*;

fn host_triple() -> String {
    let rustc = ["RUSTC", "CARGO_BUILD_RUSTC"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap_or_else(|error| unreachable!("{error}"))
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap_or_else(|| unreachable!("rustc -vV printed no host triple"))
        .to_owned()
}

fn assert_target_profile_rejected(repo: &crate::io::Repo) {
    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env_remove("CARGO_BUILD_TARGET")
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );
}

#[test]
fn an_unselected_builtin_target_cannot_be_hidden_as_a_nested_target() {
    let rustc = ["RUSTC", "CARGO_BUILD_RUSTC"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "rustc".into());
    let targets = Command::new(rustc)
        .args(["--print", "target-list"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(targets.status.success(), "{targets:?}");
    let targets = String::from_utf8(targets.stdout).unwrap_or_else(|error| unreachable!("{error}"));
    let host = host_triple();
    let triple = targets
        .lines()
        .find(|target| *target != host.as_str())
        .unwrap_or_else(|| unreachable!("rustc printed no non-host builtin target"));
    let target = format!("rust/target/{triple}/debug");
    let repo = workspace_below_the_root();
    own_units(&repo, "rust/target/debug", &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(
        &repo,
        &format!("{target}/deps/cross000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, &format!("\"{triple}\""));

    assert_target_profile_rejected(&repo);
}

#[test]
fn a_declared_equals_form_command_line_target_cannot_hide_cross_target_output() {
    let triple = "x86_64-unknown-linux-gnu";
    let target = format!("rust/target/{triple}/debug");
    let output = format!("{target}/deps/cross000-f00000000000000d.d");
    let repo = workspace_below_the_root();
    let invocation = format!(
        r#"{{
                "argv": ["cargo", "build", "--target={triple}"],
                "root": ".",
                "configuration": "",
                "started_at": 0,
                "seconds": 0.0,
                "log_start": 0,
                "log_end": 0,
                "compilations": [],
                "downloads": [],
                "execution": {{}}
            }}
            "#
    );
    repo.write(
        "velnor-invocations.jsonl",
        &invocation.lines().map(str::trim).collect::<String>(),
    );
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(&repo, &output, "out.d: source.rs\n");
    declaration(&repo, &format!("\"{triple}\""));

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );

    repo.write(".velnor/rust-ci.toml", "nested_target_dirs = []\n");
    let audited = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(audited.status.code(), Some(1), "{audited:?}");
    assert!(
        String::from_utf8_lossy(&audited.stderr).contains(UNMATCHED),
        "{audited:?}"
    );
}

#[test]
fn a_declared_recorded_build_target_cannot_hide_cross_target_output() {
    let triple = "x86_64-unknown-linux-gnu";
    let target = format!("rust/target/{triple}/debug");
    let output = format!("{target}/deps/cross000-f00000000000000d.d");
    let repo = workspace_below_the_root();
    let invocation = format!(
        r#"{{
                "argv": ["cargo", "build"],
                "root": ".",
                "configuration": "",
                "started_at": 0,
                "seconds": 0.0,
                "log_start": 0,
                "log_end": 0,
                "compilations": [],
                "downloads": [],
                "execution": {{"CARGO_BUILD_TARGET": "{triple}"}}
            }}
            "#
    );
    repo.write(
        "velnor-invocations.jsonl",
        &invocation.lines().map(str::trim).collect::<String>(),
    );
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(&repo, &output, "out.d: source.rs\n");
    declaration(&repo, &format!("\"{triple}\""));

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );

    repo.write(".velnor/rust-ci.toml", "nested_target_dirs = []\n");
    let audited = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(audited.status.code(), Some(1), "{audited:?}");
    assert!(
        String::from_utf8_lossy(&audited.stderr).contains(UNMATCHED),
        "{audited:?}"
    );
}

#[test]
fn a_declared_host_tuple_cannot_hide_host_target_output() {
    let rustc = ["RUSTC", "CARGO_BUILD_RUSTC"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{output:?}");
    let verbose = String::from_utf8(output.stdout).unwrap_or_else(|error| unreachable!("{error}"));
    let triple = verbose
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap_or_else(|| unreachable!("rustc -vV printed no host triple"));
    let target = format!("rust/target/{triple}/debug");
    let repo = workspace_below_the_root();
    let invocation = r#"{
        "argv": ["cargo", "build", "--target", "host-tuple"],
        "root": ".",
        "configuration": "",
        "started_at": 0,
        "seconds": 0.0,
        "log_start": 0,
        "log_end": 0,
        "compilations": [],
        "downloads": [],
        "execution": {}
    }"#;
    repo.write(
        "velnor-invocations.jsonl",
        &invocation.lines().map(str::trim).collect::<String>(),
    );
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(
        &repo,
        &format!("{target}/deps/host000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, &format!("\"{triple}\""));

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );
}

#[test]
fn a_cargo_config_host_tuple_cannot_hide_host_target_output() {
    let rustc = ["RUSTC", "CARGO_BUILD_RUSTC"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(output.status.success(), "{output:?}");
    let verbose = String::from_utf8(output.stdout).unwrap_or_else(|error| unreachable!("{error}"));
    let triple = verbose
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .unwrap_or_else(|| unreachable!("rustc -vV printed no host triple"));
    let target = format!("rust/target/{triple}/debug");
    let repo = workspace_below_the_root();
    repo.write(".cargo/config.toml", "[build]\ntarget = \"host-tuple\"\n");
    let invocation = r#"{"argv":["cargo","build"],"root":".","configuration":"","started_at":0,"seconds":0.0,"log_start":0,"log_end":0,"compilations":[],"downloads":[],"execution":{}}"#;
    repo.write("velnor-invocations.jsonl", invocation);
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(
        &repo,
        &format!("{target}/deps/host000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, &format!("\"{triple}\""));

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );
}

#[test]
fn a_declared_live_build_target_cannot_hide_cross_target_output_without_invocation_records() {
    let triple = "x86_64-unknown-linux-gnu";
    let target = format!("rust/target/{triple}/debug");
    let repo = workspace_below_the_root();
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(
        &repo,
        &format!("{target}/deps/cross000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, &format!("\"{triple}\""));

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env("CARGO_BUILD_TARGET", triple)
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("not a Cargo target root"),
        "{rejected:?}"
    );
}

#[test]
fn a_cargo_config_target_array_resolves_host_tuple_before_accepting_nested_output() {
    let triple = host_triple();
    let target = format!("rust/target/{triple}/debug");
    let repo = workspace_below_the_root();
    repo.write(".cargo/config.toml", "[build]\ntarget = [\"host-tuple\"]\n");
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, &format!("rust/target/{triple}"));
    unit(
        &repo,
        &format!("{target}/deps/host000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, &format!("\"{triple}\""));

    assert_target_profile_rejected(&repo);
}

#[test]
fn an_empty_process_build_target_fails_the_inputs_audit() {
    let repo = workspace_below_the_root();
    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env("CARGO_BUILD_TARGET", "")
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("CARGO_BUILD_TARGET is empty"),
        "{rejected:?}"
    );
}

#[test]
fn an_empty_cargo_config_build_target_fails_the_inputs_audit() {
    let repo = workspace_below_the_root();
    repo.write(".cargo/config.toml", "[build]\ntarget = \"\"\n");

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env_remove("CARGO_BUILD_TARGET")
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("build.target"),
        "{rejected:?}"
    );
}
