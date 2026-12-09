// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use velnor_test_support::{ci_safe_cargo_env, real_cargo};

use crate::delta::success;
use crate::delta_source::{fingerprint_folders, helper_at, helper_at_with_env};
use crate::io::Repo;

pub(super) struct Fixture {
    pub(super) repo: Repo,
    pub(super) directory: PathBuf,
    identity: String,
    keep_out_dir: bool,
}

impl Fixture {
    pub(super) fn new(name: &str, nested: bool) -> Self {
        let mut fixture = Self::unbuilt(name, nested);
        fixture.build_baseline(nested);
        fixture
    }

    pub(super) fn unbuilt(name: &str, nested: bool) -> Self {
        let repo = Repo::new(name);
        let directory = if nested {
            repo.root().join("nested")
        } else {
            repo.root().to_owned()
        };
        let prefix = if nested { "nested/" } else { "" };
        if nested {
            repo.write(
                "Cargo.toml",
                "[workspace]\nmembers=['outer']\nexclude=['nested']\nresolver='3'\n",
            );
            repo.write(
                "outer/Cargo.toml",
                "[package]\nname='outer'\nversion='0.1.0'\nedition='2024'\n",
            );
            repo.write("outer/src/lib.rs", "pub fn value() -> u32 { 1 }\n");
        }
        repo.write("mise.toml", "[tools]\n");
        repo.write(
            ".velnor/rust-ci.toml",
            &format!("exclude=['{prefix}local','{prefix}stable']\n"),
        );
        repo.write(".cargo/config.toml", "[build]\njobs=2\n");
        repo.write(&format!("{prefix}Cargo.toml"), "[workspace]\nmembers=['app','peer','spare']\nexclude=['local','stable']\nresolver='3'\n");
        for name in ["app", "peer", "spare", "local", "stable"] {
            let dependencies = match name {
                "app" => "[dependencies]\nlocal={path='../local'}\nstable={path='../stable'}\n",
                "peer" => "[dependencies]\napp={path='../app'}\n",
                _ => "",
            };
            repo.write(
                &format!("{prefix}{name}/Cargo.toml"),
                &format!(
                    "[package]\nname='{name}'\nversion='0.1.0'\nedition='2024'\n{dependencies}"
                ),
            );
            let body = match name {
                "app" => "local::value() + ::stable::value()",
                "peer" => "app::value()",
                _ => "1",
            };
            repo.write(
                &format!("{prefix}{name}/src/lib.rs"),
                &format!("mod stable;\npub fn value() -> u32 {{ stable::touch(); {body} }}\n"),
            );
            repo.write(
                &format!("{prefix}{name}/src/stable.rs"),
                "pub fn touch() {}\n",
            );
        }
        Self {
            repo,
            directory,
            identity: String::new(),
            keep_out_dir: false,
        }
    }

    pub(super) fn build_baseline(&mut self, nested: bool) {
        let lock = ["generate-lockfile", "--offline"];
        success(&self.cargo(&lock));
        if nested {
            success(&Self::cargo_at(&lock, self.repo.root(), self.keep_out_dir));
        }
        velnor_gen::io::write_metadata(self.repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
        self.repo.git(&["add", "--all"]);
        let checkout = velnor_gen::io::read_recorded_checkout(self.repo.root())
            .unwrap_or_else(|e| unreachable!("{e}"));
        let facts = velnor_rust::detect(&checkout.view).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(facts.rust_roots.len(), if nested { 2 } else { 1 });
        let (output, values) = self.delta_result("prepare");
        success(&output);
        values
            .lines()
            .find_map(|line| line.strip_prefix("source_identity="))
            .unwrap_or_else(|| unreachable!("{values}"))
            .clone_into(&mut self.identity);
        self.delta("apply");
        let output = self.build();
        success(&output);
        self.repo
            .write_unstaged("velnor-run.log", &String::from_utf8_lossy(&output.stderr));
    }

    pub(super) fn prepare(&mut self) {
        let (output, values) = self.delta_result("prepare");
        success(&output);
        values
            .lines()
            .find_map(|line| line.strip_prefix("source_identity="))
            .unwrap_or_else(|| unreachable!("{values}"))
            .clone_into(&mut self.identity);
    }

    pub(super) fn helper(&self, args: &[&str]) -> (Output, String) {
        if self.keep_out_dir {
            helper_at_with_env(
                &self.repo,
                args,
                Some(&self.identity),
                &self.directory,
                &[("MBX_SHARE_OUT_DIR", "0")],
            )
        } else {
            helper_at(&self.repo, args, Some(&self.identity), &self.directory)
        }
    }

    pub(super) fn keep_out_dir(&mut self) {
        self.keep_out_dir = true;
    }

    pub(super) fn prepare_inputs_lock(&self) {
        success(&self.cargo(&["generate-lockfile", "--offline"]));
        velnor_gen::io::write_metadata(self.repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
        self.repo.git(&["add", "--all"]);
        for arguments in [
            &["clippy", "--workspace", "--all-targets", "--offline"][..],
            &["build", "--workspace", "--all-targets", "--offline"][..],
        ] {
            let mut command = vec!["inputs", "build", "--", "cargo"];
            command.extend_from_slice(arguments);
            let (output, _) = helper_at_with_env(
                &self.repo,
                &command,
                None,
                &self.directory,
                &[("MBX_SHARE_OUT_DIR", "0")],
            );
            success(&output);
        }
        let (output, _) = helper_at_with_env(
            &self.repo,
            &["inputs", "audit", "--write"],
            None,
            &self.directory,
            &[("MBX_SHARE_OUT_DIR", "0")],
        );
        success(&output);
        self.repo.git(&["add", "--all"]);
        fs::remove_dir_all(self.directory.join("target")).unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(super) fn helper_with_env(
        &self,
        args: &[&str],
        name: &str,
        value: &str,
    ) -> (Output, String) {
        helper_at_with_env(
            &self.repo,
            args,
            Some(&self.identity),
            &self.directory,
            &[(name, value)],
        )
    }

    pub(super) fn build_with(&self, args: &[&str]) -> Output {
        let mut command = vec!["inputs", "build", "--", "cargo"];
        command.extend_from_slice(args);
        self.helper_with_env(&command, "MBX_SHARE_OUT_DIR", "0").0
    }

    pub(super) fn run_build_with(&self, args: &[&str]) -> Output {
        let mut command = vec![
            "run",
            "--",
            env!("CARGO_BIN_EXE_velnor-ci"),
            "inputs",
            "build",
            "--",
            "cargo",
        ];
        command.extend_from_slice(args);
        self.helper_with_env(&command, "MBX_SHARE_OUT_DIR", "0").0
    }

    pub(super) fn delta(&self, verb: &str) {
        let (output, values) = self.delta_result(verb);
        success(&output);
        if verb == "stage" {
            assert_eq!(values, "save=true\n");
        }
        println!("{}", String::from_utf8_lossy(&output.stdout));
    }

    fn delta_result(&self, verb: &str) -> (Output, String) {
        let nested = self.directory != self.repo.root();
        let args = [
            "delta",
            verb,
            "--target-dir",
            if nested { "nested/target" } else { "target" },
            "--staging-dir",
            if nested { "nested/delta" } else { "delta" },
            "--package",
            "app",
        ];
        if self.keep_out_dir {
            return helper_at_with_env(
                &self.repo,
                &args,
                Some(&self.identity),
                self.repo.root(),
                &[("MBX_SHARE_OUT_DIR", "0")],
            );
        }
        helper_at(&self.repo, &args, Some(&self.identity), self.repo.root())
    }

    fn cargo(&self, args: &[&str]) -> Output {
        Self::cargo_at(args, &self.directory, self.keep_out_dir)
    }

    fn cargo_at(args: &[&str], directory: &std::path::Path, keep_out_dir: bool) -> Output {
        let mut command = Command::new(real_cargo());
        command
            .args(args)
            .current_dir(directory)
            .env("CARGO_TARGET_DIR", directory.join("target"))
            .env_remove("RUSTC_WRAPPER")
            .env_remove("RUSTC_WORKSPACE_WRAPPER");
        ci_safe_cargo_env(&mut command);
        if keep_out_dir {
            command.env("MBX_SHARE_OUT_DIR", "0");
        }
        command.output().unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(super) fn build(&self) -> Output {
        self.cargo(&[
            "build",
            "--workspace",
            "--offline",
            "--verbose",
            "--color",
            "never",
        ])
    }

    pub(super) fn incomplete_watchsets(&self, empty: bool) {
        let mut count = 0;
        for folder in fingerprint_folders(&self.directory.join("target/debug")) {
            for file in fs::read_dir(folder).unwrap_or_else(|e| unreachable!("{e}")) {
                let file = file.unwrap_or_else(|e| unreachable!("{e}"));
                if !file.file_name().to_string_lossy().starts_with("dep-") {
                    continue;
                }
                let bytes = if empty {
                    vec![1, 0, 0, 0, 255, 1, 0, 0, 0, 0, 0, 0, 0, 0]
                } else {
                    let mut bytes = vec![1, 0, 0, 0, 255, 1, 1, 0, 0, 0, 0, 13, 0, 0, 0];
                    bytes.extend_from_slice(b"src/stable.rs");
                    bytes.extend_from_slice(&[0, 0, 0, 0, 0]);
                    bytes
                };
                fs::write(file.path(), bytes).unwrap_or_else(|e| unreachable!("{e}"));
                count += 1;
            }
        }
        assert!(count >= 5);
        success(&self.helper(&["inputs", "save"]).0);
        self.delta("stage");
    }

    pub(super) fn change(&self, path: &str, contents: &str) {
        let path = self.directory.join(path);
        fs::write(&path, contents).unwrap_or_else(|e| unreachable!("{e}"));
        fs::File::options()
            .write(true)
            .open(path)
            .and_then(|file| {
                file.set_times(
                    fs::FileTimes::new()
                        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1)),
                )
            })
            .unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(super) fn restore(&self) {
        fs::remove_dir_all(self.directory.join("target")).unwrap_or_else(|e| unreachable!("{e}"));
        self.delta("apply");
        success(&self.helper(&["inputs", "restore"]).0);
    }
}

pub(super) fn assert_units(output: &Output, compiled: &[&str], fresh: &[&str]) {
    success(output);
    let log = String::from_utf8_lossy(&output.stderr);
    for name in compiled {
        assert!(log.contains(&format!("Compiling {name} ")), "{log}");
    }
    for name in fresh {
        assert!(log.contains(&format!("Fresh {name} ")), "{log}");
    }
}

#[path = "delta_freshness/selection.rs"]
mod selection;
