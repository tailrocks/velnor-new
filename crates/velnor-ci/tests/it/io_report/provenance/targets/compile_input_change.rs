use super::*;

#[test]
fn nested_repository_compile_input_change_after_restore_is_reported() -> ResultTest {
    let (repo, root, _, _scope_cache_repo) = nested_repository_input()?;
    run_nested_cargo(&repo, &root, &repo.root().join(NESTED_TARGET), &[])?;
    repo.write("root-input.txt", "repository input changed after restore\n");
    let metrics = nested_report(&repo)?;
    assert!(
        metrics
            .verification_errors
            .iter()
            .any(|line| line.contains("witness is missing or changed")),
        "{metrics:?}"
    );
    Ok(())
}
