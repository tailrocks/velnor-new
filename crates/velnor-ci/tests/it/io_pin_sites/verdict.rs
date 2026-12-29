// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use super::allow::{Entry, Required, Unscanned};
use super::forms::{Site, Tool, UNCLASSIFIED_FORM, logical};
use super::keywords::all_sites;
use super::toml_forms::toml_sites;

const WORKERS: usize = 4;

pub(super) struct Expected {
    pub(super) rust: String,
    pub(super) mbx: String,
    pub(super) owned_rust: String,
    pub(super) owned_mbx: String,
    pub(super) exempt_mbx: String,
    pub(super) exempt_samples: BTreeSet<String>,
    pub(super) samples: BTreeSet<String>,
}

impl Expected {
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

pub(super) struct Rules<'a> {
    pub(super) entries: &'a [Entry],
    pub(super) unscanned: &'a [Unscanned],
    pub(super) required: &'a [Required],
    pub(super) forms: &'a [&'static str],
    pub(super) samples_without_mise: &'a [&'static str],
}

pub(super) enum Content {
    Text(String),
    NotRegular,
    NotUtf8,
    Unreadable(String),
}

fn sample_mise(path: &str) -> Option<&str> {
    path.strip_prefix("generator/samples/")?
        .strip_suffix("/view/mise.toml")
        .filter(|name| !name.contains('/'))
}

fn describe(sites: &[(&Site, &str, &str)]) -> String {
    sites
        .iter()
        .map(|(site, expected, line)| {
            if site.form == UNCLASSIFIED_FORM {
                format!(
                    "{}:{} no reader classifies this toolchain keyword (`{}`); add a reader or an allow entry",
                    site.line,
                    site.form,
                    line.trim()
                )
            } else {
                format!(
                    "{}:{} {} pins {} (policy {expected})",
                    site.line,
                    site.form,
                    site.tool.name(),
                    site.value
                )
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

struct Found {
    sites: Vec<Site>,
    toml_error: Option<String>,
}

fn found_in(path: &str, content: &Content) -> Found {
    let Content::Text(text) = content else {
        return Found {
            sites: Vec::new(),
            toml_error: None,
        };
    };
    let mut sites = all_sites(path, text);
    let toml_error = match toml_sites(path, text) {
        Ok(found) => {
            sites.extend(found);
            None
        }
        Err(error) => Some(error),
    };
    Found { sites, toml_error }
}

fn found_in_all(files: &[(String, Content)]) -> Vec<Found> {
    let mut found: Vec<(usize, Found)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|worker| {
                scope.spawn(move || {
                    files
                        .iter()
                        .enumerate()
                        .skip(worker)
                        .step_by(WORKERS)
                        .map(|(index, (path, content))| (index, found_in(path, content)))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| unreachable!("worker panicked"))
            })
            .collect()
    });
    found.sort_by_key(|(index, _)| *index);
    found.into_iter().map(|(_, found)| found).collect()
}

struct Scan<'a> {
    expected: &'a Expected,
    rules: &'a Rules<'a>,
    problems: Vec<String>,
    seen_forms: BTreeSet<&'static str>,
    declared: BTreeMap<String, BTreeSet<&'static str>>,
    required: BTreeMap<String, BTreeSet<&'static str>>,
    allowed: BTreeMap<usize, usize>,
    used_unscanned: BTreeSet<usize>,
}

impl Scan<'_> {
    fn unscanned(&mut self, path: &str, why: &str) {
        if let Some(index) = self
            .rules
            .unscanned
            .iter()
            .position(|entry| entry.covers(path))
        {
            self.used_unscanned.insert(index);
        } else {
            self.problems.push(format!(
                "{path}: {why} and is not listed in UNSCANNED, so its pins are never read"
            ));
        }
    }

    fn file(&mut self, path: &str, content: &Content, found: Found) {
        let text = match content {
            Content::Text(text) => text,
            Content::NotRegular => return self.unscanned(path, "is not a regular file"),
            Content::NotUtf8 => return self.unscanned(path, "is not UTF-8 text"),
            Content::Unreadable(error) => {
                return self.problems.push(format!("{path}: {error}"));
            }
        };
        let Found { sites, toml_error } = found;
        if let Some(error) = toml_error {
            self.problems
                .push(format!("{path}: not valid TOML: {error}"));
        }
        let pins = || sites.iter().filter(|site| site.form != UNCLASSIFIED_FORM);
        let forms: BTreeSet<&'static str> = pins().map(|site| site.form).collect();
        self.seen_forms.extend(&forms);
        if let Some(name) = sample_mise(path) {
            let tools = pins().map(|site| site.tool.name()).collect();
            self.declared.insert(name.to_owned(), tools);
        }
        if self
            .rules
            .required
            .iter()
            .any(|required| required.path == path)
        {
            self.required.insert(path.to_owned(), forms);
        }
        self.judge(path, text, &sites);
    }

    fn judge(&mut self, path: &str, text: &str, sites: &[Site]) {
        if sites
            .iter()
            .all(|site| site.value == self.expected.value(path, site.tool))
        {
            return;
        }
        let lines: BTreeMap<usize, String> = logical(text)
            .into_iter()
            .map(|line| (line.number, line.text))
            .collect();
        let mut wrong = Vec::new();
        for site in sites {
            let want = self.expected.value(path, site.tool);
            if site.value == want {
                continue;
            }
            let line = lines.get(&site.line).map_or("", String::as_str);
            let owned = self.expected.owned(site.tool);
            let allowed = self.rules.entries.iter().position(|entry| {
                entry.covers(path, line) && entry.allows(path, &site.value, owned)
            });
            if let Some(index) = allowed {
                *self.allowed.entry(index).or_default() += 1;
            } else {
                wrong.push((site, want, line));
            }
        }
        if !wrong.is_empty() {
            self.problems.push(format!("{path}: {}", describe(&wrong)));
        }
    }

    fn stale_entries(&mut self) {
        for (index, entry) in self.rules.entries.iter().enumerate() {
            let found = self.allowed.get(&index).copied().unwrap_or(0);
            if entry.reason.is_empty() {
                self.problems.push(format!("{} has no reason", entry.path));
            }
            if entry.unanchored_unclassified() {
                self.problems.push(format!(
                    "{} allows <unclassified> mentions without a needle; name the line it covers",
                    entry.path
                ));
            }
            if found != entry.sites {
                self.problems.push(format!(
                    "{} {:?} allows {} stale pins but {found} were found; fix the count or delete the entry",
                    entry.path, entry.needle, entry.sites
                ));
            }
        }
        for (index, entry) in self.rules.unscanned.iter().enumerate() {
            if entry.reason.is_empty() {
                self.problems.push(format!("{} has no reason", entry.path));
            }
            if !self.used_unscanned.contains(&index) {
                self.problems.push(format!(
                    "{} is listed in UNSCANNED but holds no unscanned file; delete the entry",
                    entry.path
                ));
            }
        }
    }

    fn requirements(&mut self) {
        for required in self.rules.required {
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
        for form in self.rules.forms {
            if !self.seen_forms.contains(form) {
                self.problems
                    .push(format!("no tracked file has the pin form {form}"));
            }
        }
    }

    fn samples(&mut self) {
        let without: Vec<&str> = self
            .expected
            .samples
            .iter()
            .map(String::as_str)
            .filter(|name| !self.declared.contains_key(*name))
            .collect();
        if without != self.rules.samples_without_mise {
            self.problems.push(format!(
                "samples without view/mise.toml are {without:?}; expected {:?}",
                self.rules.samples_without_mise
            ));
        }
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

pub(super) fn verdict(
    expected: &Expected,
    rules: &Rules<'_>,
    files: &[(String, Content)],
) -> Vec<String> {
    let mut scan = Scan {
        expected,
        rules,
        problems: Vec::new(),
        seen_forms: BTreeSet::new(),
        declared: BTreeMap::new(),
        required: BTreeMap::new(),
        allowed: BTreeMap::new(),
        used_unscanned: BTreeSet::new(),
    };
    if files.is_empty() {
        scan.problems.push("no file is tracked".to_owned());
    }
    if expected.samples.is_empty() {
        scan.problems.push("no generator sample".to_owned());
    }
    for ((path, content), found) in files.iter().zip(found_in_all(files)) {
        scan.file(path, content, found);
    }
    scan.stale_entries();
    scan.requirements();
    scan.samples();
    scan.problems
}
