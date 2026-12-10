// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod allow;
mod forms;
mod scanner;

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::Path;
use std::process::Command;

use allow::{ENTRIES, Kind, REQUIRED, UNSCANNED};
use forms::{Site, Tool, text_sites, toml_sites};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

const SAMPLES_WITHOUT_MISE: &[&str] = &["homebrew-tap"];

const FORMS: &[&str] = &[
    "RUSTUP_TOOLCHAIN",
    "VELNOR_MISE version",
    "VELNOR_MISE specifiers",
    "exec pin",
    "rustup toolchain install",
    "image tag",
    "mise.toml tool",
    "mise.lock version",
    "mise.lock specifier",
    "rust-toolchain channel",
    "mbx action toolchain",
    "mbx action version",
    "compiler identity",
    "mbx version constant",
];

fn tracked() -> Result<Vec<String>, Box<dyn Error>> {
    let output = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(ROOT)
        .output()?;
    if !output.status.success() {
        return Err("git ls-files failed".into());
    }
    Ok(String::from_utf8(output.stdout)?
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

fn read_toml(path: &Path) -> Result<Option<toml::Table>, Box<dyn Error>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.parse()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn policy_value<'a>(
    policy: &'a toml::Table,
    keys: &[&str],
) -> Result<&'a toml::Value, Box<dyn Error>> {
    let (first, rest) = keys.split_first().ok_or("no policy key")?;
    let mut value = policy.get(*first);
    for key in rest {
        value = value.and_then(|table| table.get(*key));
    }
    value.ok_or_else(|| format!("version-policy.toml has no {}", keys.join(".")).into())
}

fn policy_str<'a>(policy: &'a toml::Table, keys: &[&str]) -> Result<&'a str, Box<dyn Error>> {
    policy_value(policy, keys)?
        .as_str()
        .ok_or_else(|| format!("version-policy.toml {} is not a string", keys.join(".")).into())
}

struct Expected {
    rust: String,
    mbx: String,
    owned_rust: String,
    owned_mbx: String,
    exempt_mbx: String,
    exempt_samples: BTreeSet<String>,
    samples: BTreeSet<String>,
}

impl Expected {
    fn new() -> Result<Self, Box<dyn Error>> {
        let root = Path::new(ROOT);
        let policy = read_toml(&root.join(".velnor/version-policy.toml"))?
            .ok_or("version-policy.toml is missing")?;
        let action = ["exemptions", "mbx-action-release"];
        let exempt_samples = policy_value(&policy, &[action[0], action[1], "samples"])?
            .as_array()
            .ok_or("exemptions.mbx-action-release.samples is not a list")?
            .iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut samples = BTreeSet::new();
        for entry in std::fs::read_dir(root.join("generator/samples"))? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if !name.starts_with(".velnor-gen-") {
                samples.insert(name);
            }
        }
        Ok(Self {
            rust: policy_str(&policy, &["tools", "rust"])?.to_owned(),
            mbx: policy_str(&policy, &["tools", "mr-boxington"])?.to_owned(),
            owned_rust: policy_str(&policy, &["exemptions", "owned-tool-bootstrap", "rust"])?
                .to_owned(),
            owned_mbx: policy_str(&policy, &["exemptions", "owned-tool-bootstrap", "version"])?
                .to_owned(),
            exempt_mbx: policy_str(&policy, &[action[0], action[1], "version"])?.to_owned(),
            exempt_samples,
            samples,
        })
    }

    fn value(&self, path: &str, tool: Tool) -> &str {
        match tool {
            Tool::Rust => &self.rust,
            Tool::Mbx => {
                let sample = path
                    .strip_prefix("generator/samples/")
                    .and_then(|rest| rest.split_once('/'))
                    .map(|(name, _)| name);
                if sample.is_some_and(|name| self.exempt_samples.contains(name)) {
                    &self.exempt_mbx
                } else {
                    &self.mbx
                }
            }
        }
    }

    fn owned(&self, tool: Tool) -> &str {
        match tool {
            Tool::Rust => &self.owned_rust,
            Tool::Mbx => &self.owned_mbx,
        }
    }
}

fn sample_mise(path: &str) -> Option<&str> {
    path.strip_prefix("generator/samples/")?
        .strip_suffix("/view/mise.toml")
        .filter(|name| !name.contains('/'))
}

fn describe(sites: &[(&Site, &str)]) -> String {
    sites
        .iter()
        .map(|(site, expected)| {
            format!(
                "{}:{} {} pins {} (policy {expected})",
                site.line,
                site.form,
                site.tool.name(),
                site.value
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Default)]
struct Scan {
    problems: Vec<String>,
    seen_forms: BTreeSet<&'static str>,
    declared: BTreeMap<String, BTreeSet<&'static str>>,
    required: BTreeMap<String, BTreeSet<&'static str>>,
    used_entries: BTreeSet<usize>,
    used_unscanned: BTreeSet<usize>,
}

impl Scan {
    fn unscanned(&mut self, path: &str, why: &str) {
        if let Some(index) = UNSCANNED.iter().position(|entry| entry.covers(path)) {
            self.used_unscanned.insert(index);
        } else {
            self.problems.push(format!(
                "{path}: {why} and is not listed in UNSCANNED, so its pins are never read"
            ));
        }
    }

    fn file(&mut self, expected: &Expected, path: &str) {
        let file = Path::new(ROOT).join(path);
        if !std::fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file()) {
            return self.unscanned(path, "is not a regular file");
        }
        let bytes = match std::fs::read(&file) {
            Ok(bytes) => bytes,
            Err(error) => return self.problems.push(format!("{path}: {error}")),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return self.unscanned(path, "is not UTF-8 text");
        };
        let mut sites = text_sites(path, &text);
        match toml_sites(path, &text) {
            Ok(found) => sites.extend(found),
            Err(error) => self
                .problems
                .push(format!("{path}: not valid TOML: {error}")),
        }
        let forms: BTreeSet<&'static str> = sites.iter().map(|site| site.form).collect();
        self.seen_forms.extend(&forms);
        if let Some(name) = sample_mise(path) {
            let tools = sites.iter().map(|site| site.tool.name()).collect();
            self.declared.insert(name.to_owned(), tools);
        }
        if REQUIRED.iter().any(|required| required.path == path) {
            self.required.insert(path.to_owned(), forms);
        }
        self.judge(expected, path, &text, &sites);
    }

    fn judge(&mut self, expected: &Expected, path: &str, text: &str, sites: &[Site]) {
        let lines: Vec<&str> = text.lines().collect();
        let mut wrong = Vec::new();
        for site in sites {
            let want = expected.value(path, site.tool);
            if site.value == want {
                continue;
            }
            let line = lines
                .get(site.line.wrapping_sub(1))
                .copied()
                .unwrap_or_default();
            let allowed = ENTRIES.iter().position(|entry| {
                entry.covers(path, line)
                    && (entry.kind == Kind::Historical || site.value == expected.owned(site.tool))
            });
            if let Some(index) = allowed {
                self.used_entries.insert(index);
            } else {
                wrong.push((site, want));
            }
        }
        if !wrong.is_empty() {
            self.problems.push(format!("{path}: {}", describe(&wrong)));
        }
    }

    fn coverage(&mut self, expected: &Expected) {
        for (index, entry) in ENTRIES.iter().enumerate() {
            assert!(!entry.reason.is_empty(), "{} has no reason", entry.path);
            assert!(
                self.used_entries.contains(&index),
                "{} is allowlisted but allows no stale pin; delete the entry",
                entry.path
            );
        }
        for (index, entry) in UNSCANNED.iter().enumerate() {
            assert!(!entry.reason.is_empty(), "{} has no reason", entry.path);
            assert!(
                self.used_unscanned.contains(&index),
                "{} is listed in UNSCANNED but holds no unscanned file; delete the entry",
                entry.path
            );
        }
        for required in REQUIRED {
            let Some(forms) = self.required.get(required.path) else {
                self.problems
                    .push(format!("{} is required and is not tracked", required.path));
                continue;
            };
            for form in required.forms {
                if !forms.contains(form) {
                    self.problems
                        .push(format!("{} holds no {form} pin", required.path));
                }
            }
        }
        let missing: Vec<&&str> = FORMS
            .iter()
            .filter(|form| !self.seen_forms.contains(**form))
            .collect();
        assert!(
            missing.is_empty(),
            "no tracked file has the pin forms {missing:?}"
        );
        let without: Vec<&str> = expected
            .samples
            .iter()
            .map(String::as_str)
            .filter(|name| !self.declared.contains_key(*name))
            .collect();
        assert_eq!(
            without, SAMPLES_WITHOUT_MISE,
            "samples without view/mise.toml; list a new one in SAMPLES_WITHOUT_MISE only when its view has none"
        );
        for (name, tools) in &self.declared {
            for tool in [Tool::Rust, Tool::Mbx] {
                if !tools.contains(tool.name()) {
                    self.problems.push(format!(
                        "sample {name}: view/mise.toml pins no {}",
                        tool.name()
                    ));
                }
            }
        }
    }
}

#[test]
fn every_tracked_rust_and_mbx_pin_matches_the_version_policy() -> Result<(), Box<dyn Error>> {
    let expected = Expected::new()?;
    let files = tracked()?;
    assert!(!files.is_empty(), "git ls-files lists no file");
    assert!(!expected.samples.is_empty(), "no generator sample");
    let mut scan = Scan::default();
    for path in &files {
        scan.file(&expected, path);
    }
    scan.coverage(&expected);
    assert!(
        scan.problems.is_empty(),
        "{} problems with rust or mr-boxington pins against .velnor/version-policy.toml:\n{}",
        scan.problems.len(),
        scan.problems.join("\n")
    );
    Ok(())
}
