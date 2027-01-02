// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use super::Repo;

pub(super) fn binary_fixture() -> Repo {
    fixture(false)
}

pub(super) fn scripted_binary_fixture() -> Repo {
    fixture(true)
}

fn fixture(scripted: bool) -> Repo {
    let repo = Repo::new("prune binary check");
    repo.write_all(&[
        ("Cargo.toml", "[workspace]\nmembers = ['bin', 'lib', 'leaf', 'control']\nresolver = '2'\n"),
        (".cargo/config.toml", "[net]\noffline = true\n"),
        ("bin/Cargo.toml", "[package]\nname = 'bin'\nversion = '0.1.0'\nedition = '2024'\n[features]\nlocal-mode = []\ntest-support = []\n[dependencies]\nlocal-lib = { path = '../lib' }\ncontrol-lib = { path = '../control' }\n"),
        ("bin/src/main.rs", "fn main() { assert_eq!(local_lib::leaf(), 1); let _ = env!(\"CARGO_PKG_VERSION\"); }\n#[test]\nfn works() { assert_eq!(local_lib::leaf(), 1); }\n"),
        ("lib/Cargo.toml", "[package]\nname = 'local-lib'\nversion = '0.1.0'\nedition = '2024'\n[dependencies]\nleaf = { path = '../leaf' }\n"),
        ("lib/src/lib.rs", "pub fn leaf() -> u8 { leaf::leaf() }\n"),
        ("leaf/Cargo.toml", "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2024'\n"),
        ("leaf/src/lib.rs", "pub fn leaf() -> u8 { 1 }\n"),
        ("control/Cargo.toml", "[package]\nname = 'control-lib'\nversion = '0.1.0'\nedition = '2024'\n"),
        ("control/src/lib.rs", "pub fn control() -> u8 { 0 }\n"),
    ]);
    if scripted {
        repo.write(
            "bin/build.rs",
            "fn main() { println!(\"cargo:rerun-if-changed=build.rs\"); }\n",
        );
    }
    finish(repo, "bin")
}

pub(super) fn root_single_package_binary_fixture() -> Repo {
    let repo = Repo::new("prune single package binary");
    repo.write_all(&[
        (
            "Cargo.toml",
            "[package]\nname = 'solo'\nversion = '0.1.0'\nedition = '2024'\n[features]\nlocal-mode = []\ntest-support = []\n[[bin]]\nname = 'solo-tool'\npath = 'src/bin/solo-tool.rs'\n",
        ),
        (".cargo/config.toml", "[net]\noffline = true\n"),
        (
            "src/bin/solo-tool.rs",
            "fn main() { assert_eq!(value(), 1); }\nfn value() -> u8 { 1 }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() { assert_eq!(super::value(), 1); }\n}\n",
        ),
    ]);
    finish(repo, "solo")
}

pub(super) const LAYOUT_PACKAGE: &str = "cache-layout-probe";

pub(super) fn layout_binary_fixture(binaries: &[(&str, &str)]) -> Repo {
    let repo = Repo::new("prune binary layout");
    repo.write(
        "Cargo.toml",
        &format!("[package]\nname = '{LAYOUT_PACKAGE}'\nversion = '0.1.0'\nedition = '2024'\n[features]\nlocal-mode = []\ntest-support = []\n"),
    );
    repo.write(".cargo/config.toml", "[net]\noffline = true\n");
    for (name, source) in binaries {
        repo.write(&format!("src/bin/{name}.rs"), source);
    }
    finish(repo, LAYOUT_PACKAGE)
}

fn finish(repo: Repo, package_name: &str) -> Repo {
    let mut command = Command::new(super::toolchain_binary("cargo"));
    command
        .args(["generate-lockfile", "--offline"])
        .current_dir(repo.root())
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env_remove("CARGO_TARGET_DIR");
    velnor_test_support::isolate_mise(&mut command, repo.root());
    let output = command
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    super::success(&output);
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../generator/samples");
    for (from, to) in [
        ("full-run-cron/view/mise.toml", "mise.toml"),
        ("full-run-cron/view/mise.lock", "mise.lock"),
        (
            "helper-lock/view/.velnor/rust-ci.lock",
            ".velnor/rust-ci.lock",
        ),
    ] {
        let source =
            fs::read_to_string(samples.join(from)).unwrap_or_else(|error| unreachable!("{error}"));
        let text = if to == "mise.toml" {
            source
                .split("\n[wrappers.cargo]")
                .next()
                .unwrap_or_default()
                .replace(", mr_boxington = true", "")
                .trim_end()
                .to_owned()
                + "\n"
        } else {
            source
        };
        repo.write(to, &text);
    }
    velnor_gen::io::write_metadata(repo.root()).unwrap_or_else(|error| unreachable!("{error}"));
    repo.git(&["add", "--all"]);
    let checkout = velnor_gen::io::read_recorded_checkout(repo.root())
        .unwrap_or_else(|error| unreachable!("{error}"));
    let metadata = checkout
        .view
        .rust_metadata
        .values()
        .next()
        .unwrap_or_else(|| unreachable!("checkout has no Rust metadata"));
    let package = metadata
        .members
        .iter()
        .find(|package| package.name.as_str() == package_name)
        .unwrap_or_else(|| unreachable!("binary package is absent from metadata"));
    let lock = checkout
        .view
        .files
        .get(&velnor_model::RepoPath::from_static("Cargo.lock"))
        .unwrap_or_else(|| unreachable!("Cargo.lock is absent from checkout"));
    assert!(
        velnor_rust::prove_local_dependency_closure(
            std::str::from_utf8(lock)
                .unwrap_or_else(|error| unreachable!("Cargo.lock is not UTF-8: {error}")),
            &package.manifest,
            &metadata.members
        )
        .is_some()
    );
    repo
}

pub(super) fn cargo_command(repo: &Repo, args: &[&str]) {
    cargo_command_for(repo, "bin", args);
}

pub(super) fn cargo_command_for(repo: &Repo, package: &str, args: &[&str]) {
    cargo_command_for_with_auto_install(repo, package, args, "0");
}

pub(super) fn unsupported_launch(repo: &Repo) {
    cargo_command_for_with_auto_install(repo, "bin", &["check"], "1");
}

fn cargo_command_for_with_auto_install(
    repo: &Repo,
    package: &str,
    args: &[&str],
    auto_install: &str,
) {
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    let cargo = super::toolchain_binary("cargo");
    let rustc = super::toolchain_binary("rustc");
    let named_check = args == ["check"];
    let mut command = vec!["run", "--", cargo.as_str()];
    command.extend_from_slice(args);
    if named_check {
        command.extend_from_slice(&["-p", package, "--locked"]);
    } else {
        command.extend_from_slice(&["--locked", "-p", package, "--target-dir"]);
    }
    let target = repo.root().join("owned-target");
    if !named_check {
        command.push(target.to_str().unwrap_or_else(|| unreachable!()));
    }
    command.push("--message-format=json-render-diagnostics");
    let mut process = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    process
        .args(&command)
        .current_dir(repo.root())
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").unwrap_or_else(|| unreachable!("PATH is unset")),
        )
        .env("HOME", repo.root())
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("RUSTUP_AUTO_INSTALL", auto_install)
        .env("RUSTC", rustc);
    job_environment(&mut process);
    velnor_test_support::isolate_mise(&mut process, repo.root());
    if named_check {
        process.env("CARGO_TARGET_DIR", target);
    }
    for key in ["RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
        if let Some(value) = std::env::var_os(key) {
            process.env(key, value);
        }
    }
    let output = process
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    super::success(&output);
}

pub(super) const SECRET: (&str, &str) = ("VELNOR_FIXTURE_TOKEN", "fixture-secret-value");

pub(super) fn job_environment(process: &mut Command) {
    process
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_TERM_COLOR", "always")
        .env("CARGO_LOG", "")
        .env(SECRET.0, SECRET.1);
}

fn clippy_failure_kind(output: &std::process::Output) -> &'static str {
    let output = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.contains("feature")
        && (output.contains("not found") || output.contains("does not contain"))
    {
        "unsupported-feature"
    } else if output.contains("warning:") {
        "warning-denied"
    } else if output.contains("could not find") || output.contains("No such file") {
        "tool-not-found"
    } else if output.contains("error:") {
        "cargo-diagnostic-error"
    } else {
        "nonzero-without-cargo-diagnostic"
    }
}

pub(super) fn clippy_command(repo: &Repo) {
    clippy_workspace(repo, None);
}

pub(super) fn clippy_workspace(repo: &Repo, manifest: Option<&str>) {
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    let rustc = super::toolchain_binary("rustc");
    let toolchain_bin = std::path::Path::new(&rustc)
        .parent()
        .unwrap_or_else(|| unreachable!("rustc has no parent directory"));
    let inherited_path = std::env::var_os("PATH").unwrap_or_else(|| unreachable!("PATH is unset"));
    let path = std::env::join_paths(
        std::iter::once(toolchain_bin.to_path_buf()).chain(std::env::split_paths(&inherited_path)),
    )
    .unwrap_or_else(|error| unreachable!("cannot construct Clippy PATH: {error}"));
    let helper = env!("CARGO_BIN_EXE_velnor-ci");
    let mut args = vec![
        "run",
        "--",
        helper,
        "inputs",
        "build",
        "--",
        "cargo-clippy",
        "clippy",
    ];
    if let Some(manifest) = manifest {
        args.extend(["--manifest-path", manifest]);
    }
    args.extend([
        "--workspace",
        "--all-targets",
        "--locked",
        "--offline",
        "--message-format=json-render-diagnostics",
    ]);
    if manifest.is_none() {
        args.extend(["--features", "local-mode,test-support"]);
    }
    args.extend(["--", "-D", "warnings"]);
    let mut process = Command::new(helper);
    process
        .env_clear()
        .env("PATH", path)
        .args(args)
        .current_dir(repo.root())
        .env("HOME", repo.root())
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("CARGO_TARGET_DIR", repo.root().join("owned-target"))
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("CARGO_NET_OFFLINE", "true")
        .env("RUSTC", rustc);
    job_environment(&mut process);
    velnor_test_support::isolate_mise(&mut process, repo.root());
    for key in ["RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
        if let Some(value) = std::env::var_os(key) {
            process.env(key, value);
        }
    }
    let output = process
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    velnor_test_support::assert_no_temporary_mise_links();
    assert!(
        output.status.success(),
        "Clippy command failed with exit code {:?}: {}",
        output.status.code(),
        clippy_failure_kind(&output)
    );
}
