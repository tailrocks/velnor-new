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
    let repo = Repo::new("prune-binary-check");
    repo.write_all(&[
        ("Cargo.toml", "[workspace]\nmembers = ['bin', 'lib', 'leaf', 'control']\nresolver = '2'\n"),
        (".cargo/config.toml", "[net]\noffline = true\n"),
        ("bin/Cargo.toml", "[package]\nname = 'bin'\nversion = '0.1.0'\nedition = '2024'\n[features]\nlocal-mode = []\ntest-support = []\n[dependencies]\nlocal-lib = { path = '../lib' }\ncontrol-lib = { path = '../control' }\n"),
        ("bin/src/main.rs", "fn main() { assert_eq!(local_lib::leaf(), 1); }\n#[test]\nfn works() { assert_eq!(local_lib::leaf(), 1); }\n"),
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
    let output = Command::new(super::toolchain_binary("cargo"))
        .args(["generate-lockfile", "--offline"])
        .current_dir(repo.root())
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env_remove("CARGO_TARGET_DIR")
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
        .find(|package| package.name.as_str() == "bin")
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
        .envs(velnor_rust::GENERATED_CARGO_ENV)
        .env("RUSTUP_AUTO_INSTALL", auto_install)
        .env("RUSTC", rustc);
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
        .envs(velnor_rust::GENERATED_CARGO_ENV)
        .env("CARGO_TARGET_DIR", repo.root().join("owned-target"))
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("RUSTC", rustc);
    for key in ["RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
        if let Some(value) = std::env::var_os(key) {
            process.env(key, value);
        }
    }
    let output = process
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(
        output.status.success(),
        "Clippy command failed with exit code {:?}: {}",
        output.status.code(),
        clippy_failure_kind(&output)
    );
}

pub(super) struct ManagedMirror {
    pub(super) config: std::path::PathBuf,
    pub(super) wrapper: std::path::PathBuf,
}

pub(super) fn managed_mirror(repo: &Repo) -> ManagedMirror {
    let root = repo.root();
    repo.write_unstaged("ca.pem", "local HTTP registry");
    repo.write_unstaged(
        "package/probe-1.0.0/Cargo.toml",
        "[package]\nname='probe'\nversion='1.0.0'\nedition='2024'\n",
    );
    repo.write_unstaged(
        "package/probe-1.0.0/src/lib.rs",
        "pub fn value() -> u8 { 1 }\n",
    );
    let archive = root.join("probe.crate");
    let status = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(root.join("package"))
        .arg("probe-1.0.0")
        .status()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(status.success());
    let bytes = fs::read(archive).unwrap_or_else(|error| unreachable!("{error}"));
    let registry =
        crate::crates_mirror::fixture::serve(bytes.clone(), &velnor_rust::sha256_hex(&bytes))
            .unwrap_or_else(|error| unreachable!("{error}"));
    super::success(&crate::crates_mirror::fixture::setup(root, &registry.url));
    let exports =
        fs::read_to_string(root.join("env")).unwrap_or_else(|error| unreachable!("{error}"));
    let exported_path = |prefix| {
        exports
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| unreachable!("missing mirror setup export {prefix}"))
    };
    let config = exported_path("VELNOR_CARGO_CONFIG=");
    let wrapper = exported_path("VELNOR_CARGO_WRAPPER=");
    repo.write_unstaged("bin/Cargo.toml", "[package]\nname = 'bin'\nversion = '0.1.0'\nedition = '2024'\n[dependencies]\nlocal-lib = { path = '../lib' }\ncontrol-lib = { path = '../control' }\nprobe = '=1.0.0'\n");
    repo.write_unstaged(
        "bin/src/main.rs",
        "fn main() { assert_eq!(local_lib::leaf(), probe::value()); }\n",
    );
    repo.git(&["add", "--", "bin/Cargo.toml", "bin/src/main.rs"]);
    let home = root.join("cargo-home");
    assert!(!home.join("registry").exists());
    let output = Command::new(super::toolchain_binary("cargo"))
        .args(["fetch", "--config"])
        .arg(&config)
        .args(["--config", "net.offline=false"])
        .current_dir(root)
        .env("CARGO_HOME", &home)
        .env("CARGO_HTTP_PROXY", crate::io::hang_up())
        .env("NO_PROXY", "127.0.0.1")
        .env_remove("CARGO_TARGET_DIR")
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    super::success(&output);
    let requests = registry
        .requests
        .lock()
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(
        requests
            .iter()
            .any(|path| path == "/crates/probe/1.0.0/download")
    );
    drop(requests);
    assert!(home.join("registry/src").is_dir());
    repo.write_unstaged("cargo-home/config.toml", "[net]\noffline = true\n");
    velnor_gen::io::write_metadata(root).unwrap_or_else(|error| unreachable!("{error}"));
    repo.git(&["add", "Cargo.lock", ".velnor"]);
    ManagedMirror { config, wrapper }
}

pub(super) fn managed_named_check(repo: &Repo, mirror: &ManagedMirror) {
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    super::success(&managed_command(
        repo,
        mirror,
        &[
            "run",
            "--",
            env!("CARGO_BIN_EXE_velnor-ci"),
            "inputs",
            "build",
            "--",
            "cargo",
            "check",
            "-p",
            "bin",
            "--locked",
            "--message-format=json-render-diagnostics",
        ],
    ));
}

pub(super) fn managed_command(
    repo: &Repo,
    mirror: &ManagedMirror,
    args: &[&str],
) -> std::process::Output {
    let rustc = super::toolchain_binary("rustc");
    let toolchain_bin = std::path::Path::new(&rustc)
        .parent()
        .unwrap_or_else(|| unreachable!());
    let path = std::env::join_paths([
        mirror.wrapper.parent().unwrap_or_else(|| unreachable!()),
        toolchain_bin,
        std::path::Path::new("/usr/bin"),
        std::path::Path::new("/bin"),
    ])
    .unwrap_or_else(|error| unreachable!("{error}"));
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(args)
        .current_dir(repo.root())
        .env_clear()
        .env("PATH", path)
        .env("HOME", repo.root())
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("CARGO_TARGET_DIR", repo.root().join("owned-target"))
        .env("VELNOR_CARGO_CONFIG", &mirror.config)
        .env("VELNOR_CARGO_WRAPPER", &mirror.wrapper)
        .envs(velnor_rust::GENERATED_CARGO_ENV)
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("RUSTC", rustc)
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"))
}
