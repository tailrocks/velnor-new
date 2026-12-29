// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Output;

use velnor_test_support::real_cargo_str;

use super::copied::{auditing, first_on_path, toolchain};
use super::trusted::{CREDITED, accepted, control, lock_text, refused_naming};
use super::{
    NESTED_TARGET, REGISTRY, SCRIPTS, absolute, audit_recorded, declaration, prepared,
    quiet_workspace, record, refused,
};
use crate::io::Repo;

use super::super::outside_fixture::{APP_DEPS, SOMEWHERE, fake_cargo};
use super::super::{command, own_units, unit};

fn nested_build(repo: &Repo, declared: &Path, extra: &str) {
    let project = declared.join("lib-tests");
    fs::create_dir_all(&project).unwrap_or_else(|error| unreachable!("{error}"));
    let manifest = format!(
        "[package]\nname = \"lib-tests\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[[bin]]\nname = \"lib-tests\"\npath = \"main.rs\"\n\n[[bin]]\nname = \"trybuild000\"\npath = \"{case}\"\n\n[dependencies]\nlib = {{ path = \"{lib}\" }}\n\n[workspace]\n",
        case = absolute(repo, "rust/lib/ui/case.rs"),
        lib = absolute(repo, "rust/lib"),
    );
    let script = "fn main() {\n    let out = std::env::var(\"OUT_DIR\").unwrap();\n    std::fs::write(format!(\"{out}/generated.rs\"), \"pub const GENERATED: u32 = 1;\\n\").unwrap();\n}\n";
    let main = format!(
        "include!(concat!(env!(\"OUT_DIR\"), \"/generated.rs\"));\n{extra}fn main() {{}}\n"
    );
    for (file, text) in [
        ("Cargo.toml", manifest.as_str()),
        ("build.rs", script),
        ("main.rs", main.as_str()),
    ] {
        fs::write(project.join(file), text).unwrap_or_else(|error| unreachable!("{error}"));
    }
    let mut cargo = command(real_cargo_str());
    velnor_test_support::ci_safe_cargo_env(&mut cargo);
    let built = cargo
        .current_dir(&project)
        .env("CARGO_TARGET_DIR", declared)
        .env("CARGO_BUILD_BUILD_DIR", declared)
        .args(["build", "--offline", "--bins"])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(built.status.success(), "{built:?}");
}

#[test]
fn a_package_built_into_a_declared_directory_may_read_what_it_generated_but_not_outside() {
    let repo = quiet_workspace();
    unit(&repo, "rust/lib/ui/case.rs", "fn main() {}\n");
    repo.git(&["add", "--all"]);
    let outside = Repo::empty("audit-nested-outside-target");
    let base = fs::canonicalize(outside.root()).unwrap_or_else(|error| unreachable!("{error}"));
    let target = base.join("target");
    own_units(&repo, &format!("{}/debug", target.display()), SCRIPTS);
    declaration(&repo, "\"tests/trybuild\"");
    record(&repo, "cargo", &["test"], target.to_str());
    let declared = target.join("tests/trybuild");
    let audit = || -> Output {
        auditing(&repo)
            .arg("--write")
            .env("CARGO_TARGET_DIR", &target)
            .output()
            .unwrap_or_else(|error| unreachable!("{error}"))
    };

    nested_build(&repo, &declared, "");
    let output = audit();
    assert!(output.status.success(), "{output:?}");
    let written = lock_text(&repo);
    assert!(written.contains(CREDITED), "{written}");

    fs::remove_file(repo.root().join(".velnor/rust-inputs.lock"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let secret = base.join("secret.txt");
    fs::write(&secret, "secret").unwrap_or_else(|error| unreachable!("{error}"));
    let reading = format!(
        "pub const SECRET: &str = include_str!(\"{}\");\n",
        secret.display()
    );
    nested_build(&repo, &declared, &reading);
    let output = audit();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for phrase in ["secret.txt", "outside the repository"] {
        assert!(stderr.contains(phrase), "{phrase}: {output:?}");
    }
    assert!(lock_text(&repo).is_empty(), "a lock was written");
}

#[test]
fn a_declared_directory_accepts_locked_package_and_sysroot_reads_and_dependency_units() {
    let repo = prepared();
    record(&repo, "cargo", &["test"], None);
    let registry = format!("{SOMEWHERE}/cargo-home/registry/src/index");
    let sysroot = format!("{SOMEWHERE}/sysroot");
    let rust_root = absolute(&repo, "rust");
    let cargo = fake_cargo(
        &repo,
        &format!(
            "case \" $* \" in\n*\" --no-deps \"*) echo '{{\"packages\":[{{\"name\":\"lib\",\"version\":\"0.1.0\",\"id\":\"lib 0.1.0\",\"dependencies\":[],\"targets\":[],\"features\":{{}},\"source\":null,\"manifest_path\":\"{rust_root}/lib/Cargo.toml\"}}],\"workspace_members\":[\"lib 0.1.0\"],\"target_directory\":\"{rust_root}/target\",\"workspace_root\":\"{rust_root}\",\"version\":1}}';;\n*) echo '{{\"packages\":[{{\"name\":\"dep\",\"version\":\"1.0.0\",\"id\":\"dep 1.0.0\",\"dependencies\":[],\"targets\":[],\"features\":{{}},\"source\":\"{REGISTRY}\",\"manifest_path\":\"{registry}/dep-1.0.0/Cargo.toml\"}}],\"workspace_members\":[],\"target_directory\":\"{rust_root}/target\",\"workspace_root\":\"{rust_root}\",\"version\":1}}';;\nesac"
        ),
    );
    let tools = Repo::empty("audit-nested-compiler");
    tools.write_unstaged(
        "rustc.sh",
        &format!(
            "#!/bin/sh\ncase \"$*\" in '--print sysroot') echo '{sysroot}';; *) exec '{}' \"$@\";; esac\n",
            toolchain("rustc").display()
        ),
    );
    let compiler = tools.root().join("rustc.sh");
    fs::set_permissions(
        &compiler,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap_or_else(|error| unreachable!("{error}"));
    let source = absolute(&repo, "rust/lib/src/lib.rs");
    let read = format!("{source} {registry}/dep-1.0.0/src/lib.rs {sysroot}/lib/rustlib/core.rs");
    let local = format!("{NESTED_TARGET}/debug/deps/fixture-f00000000000000c.d");
    unit(&repo, &local, &format!("x.d: {read}\n"));
    unit(
        &repo,
        &format!("{NESTED_TARGET}/debug/deps/stale-f00000000000000a.d"),
        &format!("x.d: {registry}/stale-0.9.0/src/lib.rs\n"),
    );
    let audit = || -> Output {
        let mut command = auditing(&repo);
        first_on_path(
            &mut command,
            &tools,
            &format!("exec '{}' \"$@\"", real_cargo_str()),
        );
        command
            .arg("--write")
            .env("CARGO", &cargo)
            .env("RUSTC", &compiler)
            .env_remove("CARGO_PKG_NAME")
            .output()
            .unwrap_or_else(|error| unreachable!("{error}"))
    };

    let output = audit();
    assert!(output.status.success(), "{output:?}");

    unit(
        &repo,
        &local,
        &format!("x.d: {read} {registry}/payload.txt\n"),
    );
    let output = audit();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("payload.txt"),
        "{output:?}"
    );
}

#[test]
fn a_nested_unit_that_reads_a_repository_file_is_held_to_its_outside_reads_in_any_order() {
    let dependency = format!("{NESTED_TARGET}/debug/deps/dep-f00000000000000a.d");

    let repo = prepared();
    let generated = absolute(
        &repo,
        &format!("{NESTED_TARGET}/debug/build/dep/f00000000000000b/out/generated.rs"),
    );
    unit(
        &repo,
        &dependency,
        &format!("x.d: {SOMEWHERE}/dep/src/lib.rs {generated}\n"),
    );
    assert_eq!(accepted(&repo), control());

    let repo = prepared();
    let data = absolute(&repo, "shared/greeting.txt");
    unit(
        &repo,
        &dependency,
        &format!("x.d: {SOMEWHERE}/secret.txt {data}\n"),
    );
    refused_naming(&repo, &["secret.txt", "outside the repository"]);
}

#[test]
fn a_repository_link_that_leaves_the_repository_is_an_outside_read() {
    let outside = Repo::empty("audit-linked-outside");
    outside.write_unstaged("secret.txt", "secret");
    let nested = format!("{NESTED_TARGET}/debug/deps/linked-f00000000000000c.d");
    for (dep_info, source) in [
        (nested.as_str(), "rust/lib/src/lib.rs"),
        (APP_DEPS, "rust/app/src/lib.rs"),
    ] {
        let repo = prepared();
        let link = repo.root().join("rust/app/linked.txt");
        let point = |target: &Path| {
            let _ = fs::remove_file(&link);
            symlink(target, &link).unwrap_or_else(|error| unreachable!("{error}"));
        };
        point(&repo.root().join("shared/greeting.txt"));
        unit(
            &repo,
            dep_info,
            &format!(
                "x.d: {} {}\n",
                absolute(&repo, source),
                absolute(&repo, "rust/app/linked.txt")
            ),
        );
        record(&repo, "cargo", &["test"], None);
        let output = audit_recorded(&repo);
        assert!(output.status.success(), "{dep_info}: {output:?}");

        fs::remove_file(repo.root().join(".velnor/rust-inputs.lock"))
            .unwrap_or_else(|error| unreachable!("{error}"));
        point(&outside.root().join("secret.txt"));
        refused(&repo, "secret.txt");
    }
}
