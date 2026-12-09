// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::io::TestResult;
use crate::no_test_writes_syntax::*;

const PROTECTED: [&str; 5] = ["tests/data", "job_trust_views", "job_trust_snapshots", "ruleset.json", "generator/samples"];
const SELF_FILE: &str = "crates/velnor-gen/tests/it/no_test_writes.rs";
const TEMP_ONLY_FILE: &str = "crates/velnor-gen/tests/it/bless_command.rs";

fn protected(text: &str) -> bool {
    PROTECTED.iter().any(|needle| text.contains(needle)) || text.split('/').any(|part| part == "expected")
}

const TEMP_MARKERS: [&str; 8] = ["temp_dir", "tempdir", "tempfile", "TempDir", "NamedTempFile", "Scratch", "WorktreeScratch", "Repo"];
const HELPERS_THAT_WRITE_UNDER_THEIR_CALLERS_SCRATCH_ROOT: [&str; 2] = [
    "crates/velnor-gen/tests/it/io_helper_floor_cli.rs",
    "crates/velnor-gen/tests/it/io_identity.rs",
];

pub(crate) fn scan(files: &[(String, String)]) -> Result<Vec<String>, String> {
    let threads = std::thread::available_parallelism().map_or(2, usize::from).min(8);
    let chunk = files.len().div_ceil(threads).max(1);
    let results: Vec<Result<Vec<FileFacts>, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| scope.spawn(move || part.iter().map(|(path, source)| analyse(path, source)).collect()))
            .collect();
        handles.into_iter().map(|handle| handle.join().unwrap_or_else(|_| Err("a scan thread panicked".to_owned()))).collect()
    });
    let mut analysed = Vec::new();
    for result in results {
        analysed.extend(result?);
    }
    let consts = resolve_consts(&analysed);
    let writers = closure(&analysed, |fact| fact.first_write.is_some());
    let readers = closure(&analysed, |fact| fact.dynamic_read.is_some());
    let temp_roots = closure(&analysed, |fact| {
        let said = |markers: &[&str]| markers.iter().any(|marker| fact.idents.contains(*marker) || fact.strings.iter().any(|text| text.contains(marker)));
        said(&TEMP_MARKERS)
    });
    let mut found = Vec::new();
    for file in &analysed {
        for fact in &file.fns {
            let mut strings = fact.strings.clone();
            strings.extend(fact.idents.iter().filter_map(|ident| consts.get(ident).cloned()));
            let key = (file.path.as_str(), fact.name.as_str());
            let reads = fact.first_read.is_some() || readers.contains(&key);
            if reads && strings.iter().any(|text| names_a_switch(text)) {
                let line = fact.first_read.or(fact.dynamic_read).unwrap_or(fact.line);
                found.push(format!("{}:{line}: `{}` reads the environment and names an update switch", file.path, fact.name));
            }
            let mentions = |markers: &[&str]| {
                markers.iter().any(|marker| fact.idents.contains(*marker) || strings.iter().any(|text| text.contains(marker)))
            };
            let in_a_temp_root = mentions(&TEMP_MARKERS) || temp_roots.contains(&key);
            if writers.contains(&key) && !in_a_temp_root && file.path != TEMP_ONLY_FILE && strings.iter().any(|text| protected(text)) {
                let line = fact.first_write.unwrap_or(fact.line);
                found.push(format!("{}:{line}: `{}` writes where a golden is kept", file.path, fact.name));
            }
        }
    }
    found.sort();
    Ok(found)
}

fn closure<'a>(files: &'a [FileFacts], seed: impl Fn(&Facts) -> bool) -> BTreeSet<(&'a str, &'a str)> {
    let mut file_defs: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    let mut crate_defs: BTreeMap<(&str, &str), (usize, &str)> = BTreeMap::new();
    for file in files {
        for fact in &file.fns {
            *file_defs.entry((&file.path, &fact.name)).or_default() += 1;
            crate_defs.entry((crate_of(&file.path), &fact.name)).or_insert((0, &file.path)).0 += 1;
        }
    }
    let mut members: BTreeSet<(&str, &str)> = BTreeSet::new();
    for file in files {
        for fact in file.fns.iter().filter(|fact| seed(fact)) {
            members.insert((&file.path, &fact.name));
        }
    }
    loop {
        let mut grew = false;
        for file in files {
            for fact in &file.fns {
                let hit = fact.callees.iter().any(|callee| match callee {
                    Callee::Local(name) => {
                        file_defs.get(&(file.path.as_str(), name.as_str())) == Some(&1) && members.contains(&(file.path.as_str(), name.as_str()))
                    }
                    Callee::Crate(name) => crate_defs
                        .get(&(crate_of(&file.path), name.as_str()))
                        .is_some_and(|(count, owner)| *count == 1 && members.contains(&(*owner, name.as_str()))),
                });
                if hit {
                    grew |= members.insert((&file.path, &fact.name));
                }
            }
        }
        if !grew {
            break;
        }
    }
    members
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn repository_sources() -> Result<Vec<(String, String)>, Box<dyn std::error::Error>> {
    let root = repository_root().join("crates").canonicalize()?;
    let base = root.parent().ok_or("root")?.to_path_buf();
    let mut paths = Vec::new();
    for entry in fs::read_dir(&root)? {
        let crate_dir = entry?.path();
        for part in ["tests", "src"] {
            let dir = crate_dir.join(part);
            if dir.is_dir() {
                rust_files(&dir, &mut paths)?;
            }
        }
    }
    paths.sort();
    paths
        .into_iter()
        .map(|path| Ok((path.strip_prefix(&base)?.to_string_lossy().into_owned(), fs::read_to_string(&path)?)))
        .collect()
}

fn offences(path: &str, source: &str) -> Vec<String> {
    scan(&[(path.to_owned(), source.to_owned())]).unwrap_or_default()
}

#[test]
fn no_test_reads_an_update_switch_or_writes_a_golden() -> TestResult {
    let sources = repository_sources()?;
    assert!(sources.len() > 1000, "only {} sources were scanned", sources.len());
    let visited = |name: &str| sources.iter().any(|(path, _)| path.ends_with(name));
    assert!(visited("io_generated_check_repo/job_authority_inventory.rs"));
    assert!(visited(SELF_FILE));
    let all = scan(&sources)?;
    let in_a_helper_file = |line: &String| HELPERS_THAT_WRITE_UNDER_THEIR_CALLERS_SCRATCH_ROOT.iter().any(|file| line.starts_with(&format!("{file}:")));
    for file in HELPERS_THAT_WRITE_UNDER_THEIR_CALLERS_SCRATCH_ROOT {
        assert!(all.iter().any(|line| line.starts_with(&format!("{file}:"))), "{file} no longer needs its exemption");
    }
    let found: Vec<String> = all.into_iter().filter(|line| !in_a_helper_file(line)).collect();
    assert!(found.is_empty(), "tests must only compare; regenerate with `velnor-gen bless`\n{}", found.join("\n"));
    Ok(())
}

#[test]
fn an_unparseable_source_fails_the_scan() {
    assert!(scan(&[("crates/a/tests/x.rs".to_owned(), "fn (".to_owned())]).is_err());
}

#[test]
fn update_switch_reads_are_reported_in_every_form() {
    let tests = "crates/a/tests/x.rs";
    for source in [
        "#[test] fn t() { std::env::var_os(\"UPDATE_GOLDENS\"); }",
        "#[test] fn t() { std::env::var(\"VELNOR_UPDATE_GOLDENS\").ok(); }",
        "use std::env::var_os; #[test] fn t() { var_os(\"UPDATE_TRUST_SNAPSHOTS\"); }",
        "use std::env as e; #[test] fn t() { e::var_os(\"UPDATE_X\"); }",
        "#[test] fn t() { let _ = option_env!(\"UPDATE_GOLDENS\"); }",
        "#[test] fn t() { let _ = env!(\"UPDATE_GOLDENS\"); }",
        "#[test] fn t() { assert!(std::env::var_os(\"UPDATE_GOLDENS\").is_none()); }",
        "fn read(name: &str) { std::env::var(name).ok(); } #[test] fn t() { read(\"UPDATE_GOLDENS\"); }",
    ] {
        assert!(!offences(tests, source).is_empty(), "{source}");
    }
    for source in [
        "#[test] fn t() { std::env::var_os(\"CI\"); }",
        "#[test] fn t() { std::process::Command::new(\"x\").env(\"UPDATE_GOLDENS\", \"1\"); }",
        "const CLAIM_UPDATE_GUARD: &str = \"CREATE TRIGGER x BEFORE UPDATE ON y\"; #[test] fn t() { let _ = CLAIM_UPDATE_GUARD; }",
    ] {
        assert_eq!(offences(tests, source), Vec::<String>::new(), "{source}");
    }
}

#[test]
fn writes_where_a_golden_is_kept_are_reported_in_every_form() {
    let tests = "crates/a/tests/x.rs";
    for source in [
        "#[test] fn t() { std::fs::write(\"crates/b/tests/data/x\", \"\").ok(); }",
        "use std::fs; #[test] fn t(root: &std::path::Path) { fs::write(root.join(\"expected\").join(\"a\"), \"\").ok(); }",
        "use std::fs::write as put; #[test] fn t() { put(\"generator/samples/a\", \"\").ok(); }",
        "use std::fs as f; #[test] fn t() { f::create_dir_all(\"x/job_trust_views\").ok(); }",
        "fn rewrite(dir: &std::path::Path) { std::fs::remove_dir_all(dir).ok(); } #[test] fn t() { let d = std::path::Path::new(\"a/expected\"); rewrite(d); }",
        "const A: &str = concat!(\"tests/\", \"data\"); #[test] fn t() { std::fs::write(A, \"\").ok(); }",
        "macro_rules! put { ($p:expr) => { std::fs::write($p, \"\") }; } #[test] fn t() { std::fs::write(concat!(\"a/\", \"ruleset.json\"), \"\").ok(); }",
        "#[test] fn t() { assert!(std::fs::write(\"a/ruleset.json\", \"\").is_ok()); }",
        "#[test] fn t() { velnor_gen::io::write_sample(\"generator/samples/a\"); }",
    ] {
        assert!(!offences(tests, source).is_empty(), "{source}");
    }
    let sources = [
        ("crates/a/tests/consts.rs".to_owned(), "pub const DIR: &str = concat!(\"job_trust_\", \"views\");".to_owned()),
        ("crates/a/tests/x.rs".to_owned(), "#[test] fn t() { std::fs::write(DIR, \"\").ok(); }".to_owned()),
    ];
    assert!(!scan(&sources).unwrap_or_default().is_empty(), "a constant of another file");
    for source in [
        "#[test] fn t() { let dir = std::env::temp_dir(); std::fs::write(dir.join(\"a\"), \"\").ok(); }",
        "#[test] fn t() { std::fs::read_to_string(\"a/expected/b\").ok(); }",
    ] {
        assert_eq!(offences(tests, source), Vec::<String>::new(), "{source}");
    }
    let product = "crates/a/src/lib.rs";
    assert_eq!(offences(product, "pub fn w() { std::fs::write(\"generator/samples/a\", \"\").ok(); }"), Vec::<String>::new());
    assert!(!offences(product, "#[cfg(test)] mod t { #[test] fn x() { std::fs::write(\"generator/samples/a\", \"\").ok(); } }").is_empty());
}

#[test]
fn the_scan_has_one_temp_only_file_and_it_works_in_a_temp_root() -> TestResult {
    let sources = repository_sources()?;
    let (_, text) = sources.iter().find(|(path, _)| path == TEMP_ONLY_FILE).ok_or("the bless command tests are missing")?;
    assert!(text.contains("temp_dir"), "the bless command tests must work in a temporary copy");
    Ok(())
}
