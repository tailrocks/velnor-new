use super::*;

#[test]
fn nested_workspace_compile_input_matches_restored_witness() -> ResultTest {
    let (repo, root, _, _first_scope_cache_repo) = nested_repository_input()?;
    repo.write(
        &format!("{NESTED_ROOT}/Cargo.toml"),
        "[workspace]\nmembers=['a','b']\nresolver='2'\n",
    );
    repo.write(
        &format!("{NESTED_ROOT}/Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\ndependencies = [\n \"b\",\n]\n\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\n",
    );
    repo.write(
        &format!("{NESTED_ROOT}/a/Cargo.toml"),
        "[package]\nname='a'\nversion='0.1.0'\nedition='2024'\n[dependencies]\nb={path='../b'}\n",
    );
    repo.write(
        &format!("{NESTED_ROOT}/a/src/lib.rs"),
        "pub fn value() -> &'static str { b::value() }\n",
    );
    repo.write(
        &format!("{NESTED_ROOT}/b/Cargo.toml"),
        "[package]\nname='b'\nversion='0.1.0'\nedition='2024'\n",
    );
    repo.write(
        &format!("{NESTED_ROOT}/b/src/lib.rs"),
        "pub fn value() -> &'static str { include_str!(\"../../../../../../../workspace-input.txt\") }\n",
    );
    repo.write("workspace-input.txt", "workspace compile input\n");
    repo.write(
        ".velnor/rust-inputs.lock",
        &format!("{NESTED_ROOT}/listed-input.txt\ta\n"),
    );
    velnor_gen::io::write_metadata(repo.root())?;
    repo.git(&["add", "--all"]);
    repo.commit();
    let saved = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["inputs", "save", "--target-dir", NESTED_TARGET_RELATIVE])
        .current_dir(&root)
        .env("GITHUB_JOB", "rust")
        .output()?;
    assert!(saved.status.success(), "{saved:?}");
    let scope_cache_repo = Repo::empty("nested-workspace-scope-cache");
    let scope_cache = scope_cache_repo
        .root()
        .join("velnor-input-scopes-rust.json");
    let target = repo.root().join(NESTED_TARGET);
    restore_nested(&repo, &root, &target, &scope_cache)?;
    run_nested_cargo(
        &repo,
        &root,
        &target,
        &["check", "--workspace", "--locked", "--offline"],
    )?;
    let witness = fs::read_to_string(target.join(witness_file(&format!("{NESTED_ROOT}/"))))?;
    assert!(witness.contains("workspace-input.txt\t"), "{witness}");
    let metrics = nested_report(&repo)?;
    assert!(
        !metrics.verification_errors.iter().any(|line| {
            line.contains("restored input witness is missing or changed during Cargo")
        }),
        "{metrics:?}"
    );
    Ok(())
}
