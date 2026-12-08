use super::*;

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
    markers(&repo, &format!("rust/target/{triple}"));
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
        String::from_utf8_lossy(&rejected.stderr).contains("Cargo profile directory"),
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
    markers(&repo, &format!("rust/target/{triple}"));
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
        String::from_utf8_lossy(&rejected.stderr).contains("Cargo profile directory"),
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
