// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type TestResult = Result<(), Box<dyn Error>>;

struct Fixture {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    declare: &'static [&'static str],
    appends: &'static [(&'static str, &'static str)],
    watch: &'static str,
    code: Option<&'static str>,
    marker: &'static str,
}

const NEGATIVE: &[Fixture] = &[
    Fixture {
        name: "named from a sibling module",
        files: &[(
            "src/fx_named.rs",
            "pub const X: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate::named(\"X\", 1);\n",
        )],
        declare: &["fx_named"],
        appends: &[],
        watch: "src/fx_named.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "config from a sibling module",
        files: &[(
            "src/fx_config.rs",
            "pub const X: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate::config(\"rust-ci\", \"k\", None, false, 1);\n",
        )],
        declare: &["fx_config"],
        appends: &[],
        watch: "src/fx_config.rs",
        code: Some("E0624"),
        marker: "config",
    },
    Fixture {
        name: "scoped on a registered gate",
        files: &[(
            "src/fx_scoped.rs",
            "pub const fn f(g: crate::helper_gate::HelperGate) -> crate::helper_gate::HelperGate { g.scoped(\"a\") }\n",
        )],
        declare: &["fx_scoped"],
        appends: &[],
        watch: "src/fx_scoped.rs",
        code: Some("E0624"),
        marker: "scoped",
    },
    Fixture {
        name: "via on a registered gate",
        files: &[(
            "src/fx_via.rs",
            "pub const fn f(g: crate::helper_gate::HelperGate) -> crate::helper_gate::HelperGate { g.via(\"0123456\") }\n",
        )],
        declare: &["fx_via"],
        appends: &[],
        watch: "src/fx_via.rs",
        code: Some("E0624"),
        marker: "via",
    },
    Fixture {
        name: "qualified path",
        files: &[(
            "src/fx_qualified.rs",
            "pub const X: crate::helper_gate::HelperGate = <crate::helper_gate::HelperGate>::named(\"X\", 1);\n",
        )],
        declare: &["fx_qualified"],
        appends: &[],
        watch: "src/fx_qualified.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "type alias",
        files: &[(
            "src/fx_alias.rs",
            "type G = crate::helper_gate::HelperGate;\npub const X: G = G::named(\"X\", 1);\n",
        )],
        declare: &["fx_alias"],
        appends: &[],
        watch: "src/fx_alias.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "use as",
        files: &[(
            "src/fx_use_as.rs",
            "use crate::helper_gate::HelperGate as G;\npub const X: G = G::named(\"X\", 1);\n",
        )],
        declare: &["fx_use_as"],
        appends: &[],
        watch: "src/fx_use_as.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "macro defined in a sibling module",
        files: &[(
            "src/fx_macro.rs",
            "macro_rules! make { () => { crate::helper_gate::HelperGate::named(\"X\", 1) }; }\npub const X: crate::helper_gate::HelperGate = make!();\n",
        )],
        declare: &["fx_macro"],
        appends: &[],
        watch: "src/fx_macro.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "include! of a file",
        files: &[
            ("src/fx_include.rs", "include!(\"fx_included.rs\");\n"),
            (
                "src/fx_included.rs",
                "pub const X: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate::named(\"X\", 1);\n",
            ),
        ],
        declare: &["fx_include"],
        appends: &[],
        watch: "src/fx_included.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "#[path] module",
        files: &[(
            "src/fx_pathed.rs",
            "pub const X: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate::named(\"X\", 1);\n",
        )],
        declare: &[],
        appends: &[(
            "src/lib.rs",
            "#[path = \"fx_pathed.rs\"]\nmod fx_pathed_mod;\n",
        )],
        watch: "src/fx_pathed.rs",
        code: Some("E0624"),
        marker: "named",
    },
    Fixture {
        name: "an unlisted gate declared in key_gates/rust_ci.rs",
        files: &[],
        declare: &[],
        appends: &[(
            "src/key_gates/rust_ci.rs",
            "\npub const ROGUE: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate::config(\"rust-ci\", \"rogue\", None, false, 1);\n",
        )],
        watch: "src/key_gates/rust_ci.rs",
        code: Some("E0624"),
        marker: "config",
    },
    Fixture {
        name: "an unlisted gate declared in key_gates/release.rs",
        files: &[],
        declare: &[],
        appends: &[(
            "src/key_gates/release.rs",
            "\npub const ROGUE: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate::named(\"ROGUE\", 1);\n",
        )],
        watch: "src/key_gates/release.rs",
        code: Some("E0624"),
        marker: "named",
    },
];

const FIELDS: &[Fixture] = &[Fixture {
    name: "a struct literal",
    files: &[(
        "src/fx_literal.rs",
        "pub const X: crate::helper_gate::HelperGate = crate::helper_gate::HelperGate { id: crate::helper_gate::GateId::Name(\"X\"), patch: 1, via: None };\n",
    )],
    declare: &["fx_literal"],
    appends: &[],
    watch: "src/fx_literal.rs",
    code: Some("E0451"),
    marker: "patch",
}];

const CONTROL: &[Fixture] = &[
    Fixture {
        name: "reading registered gates",
        files: &[(
            "src/fx_read.rs",
            "use crate::helper_gates::{ALL, CARRY_VERDICT_HELPER};\nuse crate::key_gates::key_gates;\npub fn f() -> u64 {\n    CARRY_VERDICT_HELPER.patch() + ALL.len() as u64 + key_gates().count() as u64 + CARRY_VERDICT_HELPER.id().to_string().len() as u64\n}\n",
        )],
        declare: &["fx_read"],
        appends: &[],
        watch: "src/fx_read.rs",
        code: None,
        marker: "",
    },
    Fixture {
        name: "building a gate inside the helper_gate module",
        files: &[],
        declare: &[],
        appends: &[(
            "src/helper_gate.rs",
            "\n#[allow(dead_code)]\nconst FIXTURE: HelperGate = HelperGate::named(\"FIXTURE\", 1);\n",
        )],
        watch: "src/helper_gate.rs",
        code: None,
        marker: "",
    },
    Fixture {
        name: "building a gate inside the generated helper_gates module",
        files: &[],
        declare: &[],
        appends: &[(
            "src/helper_gate/helper_gates.rs",
            "\n#[allow(dead_code)]\nconst FIXTURE: HelperGate = HelperGate::named(\"FIXTURE\", 1);\n",
        )],
        watch: "src/helper_gate/helper_gates.rs",
        code: None,
        marker: "",
    },
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copy_tree(from: &Path, to: &Path) -> TestResult {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn table_at<'a>(table: &'a toml::Table, path: &[&str]) -> Option<&'a toml::Table> {
    let mut at = table;
    for key in path {
        at = at.get(*key)?.as_table()?;
    }
    Some(at)
}

fn manifest(root: &Path) -> Result<String, Box<dyn Error>> {
    let workspace: toml::Table = fs::read_to_string(root.join("Cargo.toml"))?.parse()?;
    let model: toml::Table =
        fs::read_to_string(root.join("crates/velnor-model/Cargo.toml"))?.parse()?;
    let edition = table_at(&workspace, &["workspace", "package"])
        .and_then(|package| package.get("edition"))
        .and_then(toml::Value::as_str)
        .ok_or("no workspace edition")?;
    let shared =
        table_at(&workspace, &["workspace", "dependencies"]).ok_or("no workspace dependencies")?;
    let own = table_at(&model, &["dependencies"]).ok_or("velnor-model has no dependencies")?;
    let mut text = format!(
        "[package]\nname = \"velnor-model\"\nversion = \"0.0.0\"\nedition = \"{edition}\"\npublish = false\n\n[lib]\npath = \"src/lib.rs\"\ndoctest = false\n\n[workspace]\n\n[dependencies]\n"
    );
    for name in own.keys() {
        let spec = shared
            .get(name)
            .ok_or_else(|| format!("{name} is not a workspace dependency"))?;
        writeln!(text, "{name} = {spec}")?;
    }
    Ok(text)
}

fn append(path: &Path, text: &str) -> TestResult {
    let mut current = fs::read_to_string(path)?;
    current.push_str(text);
    fs::write(path, current)?;
    Ok(())
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn prepare(name: &str, fixtures: &[Fixture]) -> Result<Scratch, Box<dyn Error>> {
    let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("helper-gate-closed")
        .join(name);
    if scratch.exists() {
        fs::remove_dir_all(&scratch)?;
    }
    copy_tree(
        &root().join("crates/velnor-model/src"),
        &scratch.join("src"),
    )?;
    fs::write(scratch.join("Cargo.toml"), manifest(&root())?)?;
    fs::copy(root().join("Cargo.lock"), scratch.join("Cargo.lock"))?;
    for fixture in fixtures {
        for (path, text) in fixture.files {
            fs::write(scratch.join(path), text)?;
        }
        for module in fixture.declare {
            append(&scratch.join("src/lib.rs"), &format!("mod {module};\n"))?;
        }
        for (path, text) in fixture.appends {
            append(&scratch.join(path), text)?;
        }
    }
    Ok(Scratch(scratch))
}

struct Diagnostic {
    file: String,
    code: String,
    line: String,
}

fn rustup_rustc() -> Option<PathBuf> {
    let home = std::env::var_os("RUSTUP_HOME")?;
    let toolchain = std::env::var_os("RUSTUP_TOOLCHAIN")?
        .to_string_lossy()
        .into_owned();
    fs::read_dir(Path::new(&home).join("toolchains"))
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&toolchain))
        .map(|entry| entry.path().join("bin/rustc"))
        .find(|candidate| candidate.is_file())
}

fn check(scratch: &Scratch) -> Result<(bool, Vec<Diagnostic>, String), Box<dyn Error>> {
    let scratch = scratch.0.as_path();
    let cargo = velnor_test_support::real_cargo();
    let cargo_dir = cargo.parent().ok_or("cargo executable has no parent")?;
    let rustc = std::env::var_os("VELNOR_CARGO_REAL")
        .map(PathBuf::from)
        .and_then(|cargo| cargo.parent().map(|directory| directory.join("rustc")))
        .filter(|candidate| candidate.is_file())
        .or_else(rustup_rustc)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .map(|directory| directory.join("rustc"))
                .find(|candidate| candidate.is_file())
        })
        .ok_or("rustc is not on PATH")?;
    let rustc_dir = rustc.parent().ok_or("rustc executable has no parent")?;
    let search_path = std::env::join_paths([
        cargo_dir,
        rustc_dir,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let mirror = std::env::var_os("VELNOR_CARGO_CONFIG").filter(|path| !path.is_empty());
    let mut command = Command::new(&cargo);
    velnor_test_support::clean_cargo_env(&mut command);
    command.env("PATH", search_path);
    command.env_remove("CARGO_TARGET_DIR");
    if let Some(config) = mirror {
        command.arg("--config").arg(config);
    }
    let output = command
        .args([
            "check",
            "--offline",
            "--message-format=json",
            "--manifest-path",
        ])
        .arg(scratch.join("Cargo.toml"))
        .current_dir(scratch)
        .output()?;
    let mut found = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let message = &value["message"];
        if value["reason"] != "compiler-message" || message["level"] != "error" {
            continue;
        }
        let code = message["code"]["code"].as_str().unwrap_or("").to_owned();
        for span in message["spans"].as_array().into_iter().flatten() {
            if span["is_primary"] == true {
                found.push(Diagnostic {
                    file: span["file_name"].as_str().unwrap_or("").to_owned(),
                    code: code.clone(),
                    line: span["text"][0]["text"].as_str().unwrap_or("").to_owned(),
                });
            }
        }
    }
    Ok((
        output.status.success(),
        found,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    ))
}

fn verdicts(fixtures: &[Fixture], found: &[Diagnostic]) -> Vec<String> {
    let mut failures = Vec::new();
    for fixture in fixtures {
        let here: Vec<&Diagnostic> = found.iter().filter(|d| d.file == fixture.watch).collect();
        match fixture.code {
            None if !here.is_empty() => failures.push(format!(
                "{}: expected {} to compile, got {:?}",
                fixture.name,
                fixture.watch,
                here.iter().map(|d| d.code.as_str()).collect::<Vec<_>>()
            )),
            Some(code) => {
                let right = !here.is_empty()
                    && here
                        .iter()
                        .all(|d| d.code == code && d.line.contains(fixture.marker));
                if !right {
                    failures.push(format!(
                        "{}: expected only {code} on a line with `{}` in {}, got {:?}",
                        fixture.name,
                        fixture.marker,
                        fixture.watch,
                        here.iter()
                            .map(|d| (d.code.as_str(), d.line.trim()))
                            .collect::<Vec<_>>()
                    ));
                }
            }
            None => {}
        }
    }
    let watched: Vec<&str> = fixtures.iter().map(|f| f.watch).collect();
    for d in found.iter().filter(|d| !watched.contains(&d.file.as_str())) {
        failures.push(format!(
            "unexpected {} in {}: {}",
            d.code,
            d.file,
            d.line.trim()
        ));
    }
    failures
}

#[test]
fn no_gate_can_be_built_outside_the_helper_gate_module() -> TestResult {
    let scratch = prepare("negative", NEGATIVE)?;
    let (_, found, stderr) = check(&scratch)?;
    let failures = verdicts(NEGATIVE, &found);
    assert!(failures.is_empty(), "{}\n{stderr}", failures.join("\n"));
    Ok(())
}

#[test]
fn no_gate_can_be_built_with_a_struct_literal() -> TestResult {
    let scratch = prepare("fields", FIELDS)?;
    let (_, found, stderr) = check(&scratch)?;
    let failures = verdicts(FIELDS, &found);
    assert!(failures.is_empty(), "{}\n{stderr}", failures.join("\n"));
    Ok(())
}

#[test]
fn reading_gates_and_building_one_inside_the_module_compile() -> TestResult {
    let scratch = prepare("control", CONTROL)?;
    let (success, found, stderr) = check(&scratch)?;
    let failures = verdicts(CONTROL, &found);
    assert!(
        success && failures.is_empty(),
        "{}\n{stderr}",
        failures.join("\n")
    );
    Ok(())
}
