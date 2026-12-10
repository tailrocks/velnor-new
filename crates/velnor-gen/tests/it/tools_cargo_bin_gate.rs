// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};

const BELOW: [&str; 3] = ["0.1.81", "0.1.109", "0.1.124"];
const AT_OR_ABOVE: [&str; 3] = ["0.1.125", "0.1.126", "0.1.200"];
const SHAPES: [&str; 2] = ["", "runner = 'ubuntu-26.04-scale-set'\n"];
const STANDARD: [&str; 2] = ["~/.local/share/mise", "~/.rustup"];
fn staged() -> String {
    format!("${{{{ runner.temp }}}}/{}", velnor_model::TOOLS_STAGE_DIR)
}

fn with_proxies() -> Vec<String> {
    vec![
        "~/.local/share/mise".to_owned(),
        "~/.rustup".to_owned(),
        staged(),
    ]
}
const SOURCES: [&str; 3] = [
    "~/.cargo/registry/index",
    "~/.cargo/registry/cache",
    "~/.cargo/git/db",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Restore,
    Lookup,
    Save,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Site {
    job: String,
    kind: Kind,
    paths: Vec<String>,
}

struct Rendered {
    text: String,
    sites: Vec<Site>,
}

fn rendered(shape: &str, pin: Option<&str>) -> Result<Rendered, Box<dyn std::error::Error>> {
    let config = (!shape.is_empty()).then_some(shape.as_bytes());
    let mut repo = view(&["Cargo.toml", "tools/Cargo.toml"], config)?;
    if let Some(pin) = pin {
        pin_helper(&mut repo, pin)?;
    } else {
        repo.files.remove(&LOCK_PATH);
        repo.tracked_paths.remove(&LOCK_PATH);
    }
    let text = workflow(&repo)?;
    let yaml = crate::yaml_tree::document(&text)?;
    let mut sites = Vec::new();
    for (job, body) in yaml["jobs"].as_object().ok_or("jobs missing")? {
        for step in body["steps"].as_array().cloned().unwrap_or_default() {
            let key = step["with"]["key"].as_str().unwrap_or_default();
            if !key.starts_with("velnor-tools-") || key.starts_with("velnor-tools-anchor-") {
                continue;
            }
            let uses = step["uses"].as_str().unwrap_or_default();
            let kind = if uses.starts_with("actions/cache/save@") {
                Kind::Save
            } else if step["with"]["lookup-only"].as_str() == Some("true") {
                Kind::Lookup
            } else if uses.starts_with("actions/cache/restore@") {
                Kind::Restore
            } else {
                continue;
            };
            let paths = step["with"]["path"]
                .as_str()
                .unwrap_or_default()
                .lines()
                .map(|line| line.trim().to_owned())
                .filter(|line| !line.is_empty())
                .collect();
            sites.push(Site {
                job: job.clone(),
                kind,
                paths,
            });
        }
    }
    Ok(Rendered { text, sites })
}

fn version(pin: &str) -> (u64, u64, u64) {
    let mut parts = pin.split('.').map(|part| part.parse::<u64>().unwrap_or_default());
    (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    )
}

fn every_site_of(
    kind: Kind,
    pins: &[&str],
    expected: &[String],
) -> TestResult {
    for pin in pins {
        for shape in SHAPES {
            let rendered = rendered(shape, Some(pin))?;
            let of_kind: Vec<&Site> = rendered.sites.iter().filter(|s| s.kind == kind).collect();
            let wanted_here = kind != Kind::Lookup || !shape.is_empty() && version(pin) >= (0, 1, 109);
            assert_eq!(!of_kind.is_empty(), wanted_here, "{pin} {shape:?} {kind:?}");
            for site in of_kind {
                assert_eq!(site.paths, expected, "{pin} {shape:?} {site:?}");
            }
        }
    }
    Ok(())
}

#[test]
fn from_0_1_125_the_tools_restore_lists_the_cargo_proxies() -> TestResult {
    every_site_of(Kind::Restore, &AT_OR_ABOVE, &with_proxies())
}

#[test]
fn from_0_1_125_the_tools_save_lists_the_cargo_proxies() -> TestResult {
    every_site_of(Kind::Save, &AT_OR_ABOVE, &with_proxies())
}

#[test]
fn from_0_1_125_the_tools_lookup_lists_the_cargo_proxies() -> TestResult {
    every_site_of(Kind::Lookup, &AT_OR_ABOVE, &with_proxies())
}

#[test]
fn every_tools_cache_site_of_a_job_carries_the_same_list() -> TestResult {
    for pin in AT_OR_ABOVE {
        for shape in SHAPES {
            let rendered = rendered(shape, Some(pin))?;
            let jobs: BTreeSet<&str> = rendered.sites.iter().map(|s| s.job.as_str()).collect();
            assert!(!jobs.is_empty(), "{pin} {shape:?}");
            for job in jobs {
                let lists: BTreeSet<&Vec<String>> = rendered
                    .sites
                    .iter()
                    .filter(|s| s.job == job)
                    .map(|s| &s.paths)
                    .collect();
                assert_eq!(lists.len(), 1, "{pin} {shape:?} {job}: {lists:?}");
            }
            let line = |wanted: &str| rendered.text.lines().filter(|l| l.trim() == wanted).count();
            assert_eq!(line(&staged()), rendered.sites.len(), "{pin} {shape:?}");
            assert_eq!(line("~/.rustup"), rendered.sites.len(), "{pin} {shape:?}");
        }
    }
    Ok(())
}

#[test]
fn below_0_1_125_the_tools_cache_paths_are_the_two_directories() -> TestResult {
    for pin in BELOW {
        for shape in SHAPES {
            let rendered = rendered(shape, Some(pin))?;
            assert!(!rendered.sites.is_empty(), "{pin} {shape:?}");
            for site in &rendered.sites {
                assert_eq!(site.paths, STANDARD, "{pin} {shape:?} {site:?}");
            }
            assert!(!rendered.text.contains(".cargo/bin"), "{pin} {shape:?}");
        }
    }
    Ok(())
}

#[test]
fn an_unusable_helper_pin_never_renders_the_cargo_proxies() {
    for shape in SHAPES {
        assert!(rendered(shape, None).is_err(), "{shape:?}");
        for pin in ["latest", "0.1", "0.1.x"] {
            if let Ok(rendered) = rendered(shape, Some(pin)) {
                assert!(!rendered.text.contains(".cargo/bin"), "{pin} {shape:?}");
            }
        }
    }
}

#[test]
fn the_gate_is_exactly_0_1_125_and_moves_nothing_but_the_paths() -> TestResult {
    for shape in SHAPES {
        let below = rendered(shape, Some("0.1.124"))?;
        let at = rendered(shape, Some("0.1.125"))?;
        let shape_of = |sites: &[Site]| -> Vec<(String, Kind)> {
            sites.iter().map(|s| (s.job.clone(), s.kind)).collect()
        };
        assert_eq!(shape_of(&below.sites), shape_of(&at.sites), "{shape:?}");
        assert!(below.sites.iter().all(|s| s.paths == STANDARD), "{shape:?}");
        assert!(
            at.sites.iter().all(|s| s.paths == with_proxies()),
            "{shape:?}"
        );
    }
    Ok(())
}

#[test]
fn the_sources_family_keeps_its_paths_and_no_bare_cargo_directory_appears() -> TestResult {
    for pin in ["0.1.124", "0.1.125", "0.1.200"] {
        let text = rendered("", Some(pin))?.text;
        let cargo: BTreeSet<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("~/.cargo"))
            .collect();
        for path in SOURCES {
            assert!(cargo.contains(path), "{pin}: {path} missing from {cargo:?}");
        }
        assert!(!cargo.contains("~/.cargo"), "{pin}: {cargo:?}");
        let allowed: BTreeSet<&str> = SOURCES.iter().copied().collect();
        assert!(cargo.is_subset(&allowed), "{pin}: {cargo:?}");
    }
    Ok(())
}
