// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::{audit, own_units, unit, velnor_ci, workspace_below_the_root};
use crate::io::Repo;

const TARGET: &str = "rust/target/debug";
pub(super) const APP_DEPS: &str = "rust/target/debug/deps/app-f000000000000001.d";
const LIB_DEPS: &str = "rust/target/debug/deps/lib-f000000000000005.d";
const LIB_OUTPUT: &str = "rust/target/debug/build/lib-f000000000000008";
const APP_OUTPUT: &str = "rust/target/debug/build/app-f000000000000004/output";
pub(super) const SOMEWHERE: &str = "/velnor-test-elsewhere";

pub(super) struct Fixture {
    repo: Repo,
    alias: Repo,
}

impl std::ops::Deref for Fixture {
    type Target = Repo;

    fn deref(&self) -> &Repo {
        &self.repo
    }
}

impl Fixture {
    fn lib_output(&self, leaf: &str) -> String {
        format!("{}/repo/{LIB_OUTPUT}/{leaf}", self.alias.root().display())
    }
}

pub(super) fn units() -> Fixture {
    let repo = workspace_below_the_root();
    own_units(&repo, TARGET, &[]);
    unit(&repo, APP_OUTPUT, "cargo:rerun-if-changed=build.rs\n");
    super::inventory::build(&repo, APP_OUTPUT, None);
    unit(
        &repo,
        &format!("{TARGET}/.fingerprint/lib-f000000000000005/lib-lib.json"),
        "{\"deps\":[[0,\"build_script_build\",false,1]]}",
    );
    unit(
        &repo,
        &format!("{TARGET}/.fingerprint/lib-f000000000000008/run-build-script-build-script-build"),
        "0100000000000000",
    );
    let alias = Repo::empty("alias");
    std::os::unix::fs::symlink(repo.root(), alias.root().join("repo"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    Fixture { repo, alias }
}

fn recorded(repo: &Repo, root_output: &str) {
    unit(repo, &format!("{LIB_OUTPUT}/root-output"), root_output);
}

fn fake_script(repo: &Repo, name: &str, body: &str) -> std::path::PathBuf {
    let script = repo.root().join(name);
    fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    script
}

fn fake_compiler(repo: &Repo, prints: &str) -> std::path::PathBuf {
    let targets = "printf 'x86_64-unknown-linux-gnu\\naarch64-unknown-linux-gnu\\n'";
    let body = format!("case \"$*\" in\n'--print target-list') {targets};;\n*) {prints};;\nesac");
    fake_script(repo, "compiler.sh", &body)
}

pub(super) fn fake_cargo(repo: &Repo, body: &str) -> std::path::PathBuf {
    fake_script(repo, "cargo.sh", body)
}

pub(super) fn fake_dependency_listing(repo: &Repo, body: &str) -> std::path::PathBuf {
    let workspace_query = format!(
        "case \" $* \" in\n*\" --no-deps \"*) unset CARGO; exec '{}' \"$@\";;\nesac",
        velnor_test_support::real_cargo_str()
    );
    fake_cargo(repo, &format!("{workspace_query}\n{body}"))
}

const NO_PACKAGES: &str = "echo '{\"packages\":[]}'";

pub(super) fn lock(repo: &Repo) -> Option<String> {
    fs::read_to_string(repo.root().join(".velnor/rust-inputs.lock")).ok()
}

fn written(repo: &Repo) -> String {
    let result = velnor_ci()
        .current_dir(repo.root())
        .env("CARGO_HOME", format!("{SOMEWHERE}/cargo-home"))
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.status.success(), "{result:?}");
    lock(repo).unwrap_or_default()
}

#[test]
fn a_dep_info_read_outside_the_repository_in_no_output_directory_refuses_the_audit() {
    let repo = units();
    unit(
        &repo,
        APP_DEPS,
        &format!("out.d: app/src/lib.rs {SOMEWHERE}/docs/x.md\n"),
    );
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("outside the repository"), "{message}");
    assert!(
        message.contains(&format!("{SOMEWHERE}/docs/x.md")),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn a_dep_info_read_under_the_own_output_directory_of_an_undeclared_build_script_credits_a_dot_line()
{
    let repo = units();
    let out = repo.lib_output("out");
    recorded(&repo, &format!("{out}\n"));
    unit(
        &repo,
        LIB_DEPS,
        &format!("out.d: lib/src/lib.rs {out}/o.txt\n"),
    );
    assert_eq!(written(&repo), ".\tlib\n");
}

const LIB_FINGERPRINT: &str = "rust/target/debug/.fingerprint/lib-f000000000000005/lib-lib.json";

#[test]
fn a_dependency_renamed_like_a_build_script_never_hides_the_run_of_the_unit() {
    let repo = units();
    unit(
        &repo,
        LIB_FINGERPRINT,
        "{\"deps\":[[0,\"build_script_build\",false,2],[0,\"build_script_build\",false,1]]}",
    );
    let out = repo.lib_output("out");
    recorded(&repo, &format!("{out}\n"));
    unit(
        &repo,
        LIB_DEPS,
        &format!("out.d: lib/src/lib.rs {out}/o.txt\n"),
    );
    assert_eq!(written(&repo), ".\tlib\n");
}

#[test]
fn a_unit_that_depends_on_two_build_script_runs_refuses_the_audit() {
    let repo = units();
    unit(
        &repo,
        LIB_FINGERPRINT,
        "{\"deps\":[[0,\"build_script_build\",false,2],[0,\"build_script_build\",false,1]]}",
    );
    unit(
        &repo,
        &format!("{TARGET}/.fingerprint/lib-f000000000000009/run-build-script-build-script-build"),
        "0200000000000000",
    );
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(
        message.contains("depends on several build-script runs"),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn an_undeclared_build_script_without_a_root_output_credits_a_dot_line_to_its_package() {
    let repo = units();
    fs::remove_file(repo.root().join(format!("{LIB_OUTPUT}/root-output")))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(written(&repo), ".\tlib\n");
}

#[test]
fn a_package_reading_the_output_directory_of_another_package_refuses_the_audit() {
    let repo = units();
    let out = repo.lib_output("out");
    recorded(&repo, &format!("{out}\n"));
    unit(
        &repo,
        APP_DEPS,
        &format!("out.d: app/src/lib.rs {out}/o.txt\n"),
    );
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("outside the repository"), "{message}");
    assert!(lock(&repo).is_none());
}

#[test]
fn a_package_reading_the_output_directory_of_another_package_through_an_in_repository_path_refuses_the_audit()
 {
    let repo = units();
    let root = fs::canonicalize(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    let out = format!("{}/{LIB_OUTPUT}/out", root.display());
    recorded(&repo, &format!("{out}\n"));
    unit(&repo, &format!("{LIB_OUTPUT}/out/o.txt"), "payload");
    unit(
        &repo,
        APP_DEPS,
        &format!("out.d: app/src/lib.rs {out}/o.txt\n"),
    );
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("o.txt"), "{message}");
    assert!(
        message.contains("output directory of another package"),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn a_package_reading_the_output_directory_of_another_package_through_a_repository_symlink_refuses_the_audit()
 {
    let repo = units();
    let root = fs::canonicalize(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    let out = format!("{}/{LIB_OUTPUT}/out", root.display());
    recorded(&repo, &format!("{out}\n"));
    unit(&repo, &format!("{LIB_OUTPUT}/out/o.txt"), "payload");
    std::os::unix::fs::symlink(&out, root.join("rust/hop")).unwrap_or_else(|e| unreachable!("{e}"));
    unit(
        &repo,
        APP_DEPS,
        &format!("out.d: app/src/lib.rs {}/rust/hop/o.txt\n", root.display()),
    );
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(
        message.contains("output directory of another package"),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn a_root_output_outside_the_unit_own_output_directory_is_missing_and_never_disables_the_refusal() {
    let own = |repo: &Fixture| repo.lib_output("other");
    let recordings: [&dyn Fn(&Fixture) -> String; 6] = [
        &|_| String::new(),
        &|_| "  \n".to_owned(),
        &|_| "relative/out\n".to_owned(),
        &|_| "/\n".to_owned(),
        &|_| format!("{SOMEWHERE}/out/lib\n"),
        &own,
    ];
    for recording in recordings {
        let repo = units();
        let text = recording(&repo);
        recorded(&repo, &text);
        unit(
            &repo,
            APP_DEPS,
            &format!("out.d: app/src/lib.rs {SOMEWHERE}/docs/x.md\n"),
        );
        let refused = audit(&repo, &["--write"]);
        let message = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(1), "{text:?} {message}");
        assert!(message.contains("outside the repository"), "{message}");
        unit(&repo, APP_DEPS, "out.d: app/src/lib.rs\n");
        assert_eq!(written(&repo), ".\tlib\n", "{text:?}");
    }
}

#[test]
fn a_root_output_of_the_filesystem_root_refuses_an_outside_read() {
    let repo = units();
    recorded(&repo, "/\n");
    unit(
        &repo,
        LIB_DEPS,
        &format!("out.d: lib/src/lib.rs {SOMEWHERE}/docs/x.md\n"),
    );
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(lock(&repo).is_none());
}

#[test]
fn a_sysroot_the_compiler_does_not_print_never_makes_a_read_explained() {
    for prints in ["", "echo", "echo relative/sysroot", "echo /"] {
        let repo = units();
        let compiler = fake_compiler(&repo, prints);
        unit(
            &repo,
            APP_DEPS,
            &format!("out.d: app/src/lib.rs {SOMEWHERE}/docs/x.md\n"),
        );
        let refused = velnor_ci()
            .current_dir(repo.root())
            .env("CARGO_HOME", format!("{SOMEWHERE}/cargo-home"))
            .env("RUSTC", &compiler)
            .env("CARGO", fake_dependency_listing(&repo, NO_PACKAGES))
            .env_remove("CARGO_PKG_NAME")
            .args(["inputs", "audit", "--write"])
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        let message = String::from_utf8_lossy(&refused.stderr);
        assert_eq!(refused.status.code(), Some(1), "{prints:?} {message}");
        assert!(message.contains("outside the repository"), "{message}");
        assert!(lock(&repo).is_none());
    }
}

#[test]
fn a_root_output_above_its_bound_refuses_the_audit() {
    let repo = units();
    recorded(&repo, &format!("{SOMEWHERE}/{}\n", "x".repeat(64 << 10)));
    let refused = audit(&repo, &["--write"]);
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(
        message.contains("root-output file exceeds 8192 bytes"),
        "{message}"
    );
    assert!(lock(&repo).is_none());
}

#[test]
fn the_sysroot_is_computed_once_per_audit() {
    let repo = units();
    let log = repo.root().join("compiler.log");
    let compiler = fake_compiler(
        &repo,
        &format!("echo run >> {}\necho /velnor-test-sysroot", log.display()),
    );
    for (file, source) in [(APP_DEPS, "app"), (LIB_DEPS, "lib")] {
        unit(
            &repo,
            file,
            &format!(
                "out.d: {source}/src/lib.rs /velnor-test-sysroot/a/{source}.rs /velnor-test-sysroot/b/{source}.rs\n"
            ),
        );
    }
    let result = velnor_ci()
        .current_dir(repo.root())
        .env("CARGO_HOME", format!("{SOMEWHERE}/cargo-home"))
        .env("RUSTC", &compiler)
        .env("CARGO", fake_dependency_listing(&repo, NO_PACKAGES))
        .env_remove("CARGO_PKG_NAME")
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(result.status.success(), "{result:?}");
    let runs = fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(runs.lines().count(), 1, "{runs}");
}

#[test]
fn a_sysroot_naming_a_parent_directory_never_makes_a_read_explained() {
    let repo = units();
    let compiler = fake_compiler(&repo, "echo ..");
    let parent = fs::canonicalize(repo.root())
        .unwrap_or_else(|e| unreachable!("{e}"))
        .parent()
        .map_or_default(std::path::Path::to_path_buf);
    unit(
        &repo,
        APP_DEPS,
        &format!("out.d: app/src/lib.rs {}/elsewhere.md\n", parent.display()),
    );
    let refused = velnor_ci()
        .current_dir(repo.root())
        .env("CARGO_HOME", format!("{SOMEWHERE}/cargo-home"))
        .env("RUSTC", &compiler)
        .env("CARGO", fake_dependency_listing(&repo, NO_PACKAGES))
        .env_remove("CARGO_PKG_NAME")
        .args(["inputs", "audit", "--write"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(1), "{message}");
    assert!(message.contains("outside the repository"), "{message}");
    assert!(lock(&repo).is_none());
}

#[test]
fn a_read_of_a_missing_file_under_a_symlinked_own_output_directory_keeps_the_dot_line() {
    let repo = units();
    let out = repo.lib_output("out");
    recorded(&repo, &format!("{out}\n"));
    unit(&repo, &format!("{LIB_OUTPUT}/out/present.txt"), "payload");
    unit(
        &repo,
        LIB_DEPS,
        &format!("out.d: lib/src/lib.rs {out}/missing.txt\n"),
    );
    assert_eq!(written(&repo), ".\tlib\n");
}
