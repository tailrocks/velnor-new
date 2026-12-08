use super::*;

#[test]
fn a_recorded_custom_json_target_cannot_hide_its_output_directory() {
    let target = "rust/target/custom/debug";
    let repo = workspace_below_the_root();
    let invocation = r#"{"argv":["cargo","build","--target","specs/custom.json"],"root":".","configuration":"","started_at":0,"seconds":0.0,"log_start":0,"log_end":0,"compilations":[],"downloads":[],"execution":{}}"#;
    repo.write("velnor-invocations.jsonl", invocation);
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, "rust/target/custom");
    unit(
        &repo,
        &format!("{target}/deps/custom000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, "\"custom\"");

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
fn a_recorded_config_custom_json_target_cannot_hide_its_output_directory() {
    let target = "rust/target/custom/debug";
    let repo = workspace_below_the_root();
    let invocation = r#"{"argv":["cargo","build","--config","build.target=\"specs/custom.json\""],"root":".","configuration":"","started_at":0,"seconds":0.0,"log_start":0,"log_end":0,"compilations":[],"downloads":[],"execution":{}}"#;
    repo.write("velnor-invocations.jsonl", invocation);
    own_units(&repo, DEBUG, &[]);
    triple_markers(&repo, "rust/target/custom");
    unit(
        &repo,
        &format!("{target}/deps/custom000-f00000000000000d.d"),
        "out.d: source.rs\n",
    );
    declaration(&repo, "\"custom\"");

    let rejected = super::super::velnor_ci()
        .current_dir(repo.root())
        .env_remove("CARGO_BUILD_TARGET")
        .env("RUNNER_TEMP", repo.root())
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(stderr.contains("custom"), "{rejected:?}");
    assert!(stderr.contains("not a Cargo target root"), "{rejected:?}");
}
