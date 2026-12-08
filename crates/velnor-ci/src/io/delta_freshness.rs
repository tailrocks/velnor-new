// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::delta::{failure, safe_path};
use super::delta_source::SourceSnapshot;
use crate::cache_prune::is_hash;
use crate::error::CiError;
use velnor_model::RepoPath;

pub(super) fn invalidate(target: &Path, saved: &SourceSnapshot) -> Result<usize, CiError> {
    let directory = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let root = fs::canonicalize(directory).map_err(|e| failure(directory, &e))?;
    let text = fs::read_to_string(target.join(crate::inputs::inputs_file(
        &super::input_scopes::git_prefix(&root)?,
    )))
    .map_err(|e| failure(target, &e))?;
    if super::input_snapshot::decode(&text)?.source_identity != saved.identity {
        return Err(CiError::new(
            "delta sources differ from the saved input identity",
        ));
    }
    let before = saved.records()?;
    let tracked = super::inputs::source_files(&root)?;
    let current = SourceSnapshot {
        identity: super::delta_source::identity_of(&tracked)?,
        tracked,
    };
    let after = current.records()?;
    if before == after {
        write_invalidation_receipt(target, &BTreeSet::new())?;
        return Ok(0);
    }
    let differing = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .map(RepoPath::as_str);
    let kept = kept_packages(&root, affected_packages(&root, target, differing).as_ref());
    let fingerprints = fingerprints(target, &kept)?;
    let removed = fingerprints.len();
    let units: BTreeSet<String> = fingerprints
        .iter()
        .filter_map(|path| path.parent()?.strip_prefix(target).ok())
        .filter(|path| cargo_unit_path(path))
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    record_then_remove(target, &units, &fingerprints)?;
    Ok(removed)
}

fn record_then_remove(
    target: &Path,
    units: &BTreeSet<String>,
    paths: &[PathBuf],
) -> Result<(), CiError> {
    write_invalidation_receipt(target, units)?;
    for path in paths {
        safe_path(path)?;
        super::delta_tree::remove_node(path)?;
    }
    Ok(())
}

pub(super) fn remove_invalidation_receipt(target: &Path) -> Result<(), CiError> {
    match fs::remove_file(target.join(".velnor-invalidated-units")) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(failure(target, &error)),
    }
}

pub(super) fn invalidated_unit(unit: &Path) -> bool {
    let Some(target) = unit.ancestors().nth(4) else {
        return false;
    };
    let Ok(relative) = unit.strip_prefix(target) else {
        return false;
    };
    cargo_unit_path(relative)
        && fs::read_to_string(target.join(".velnor-invalidated-units")).is_ok_and(|receipt| {
            receipt
                .lines()
                .any(|line| line == relative.to_string_lossy())
        })
}

fn cargo_unit_path(path: &Path) -> bool {
    let parts: Vec<_> = path.components().collect();
    parts.len() == 4
        && parts[1].as_os_str() == "build"
        && is_hash(parts[3].as_os_str().to_str().unwrap_or_default())
}

fn write_invalidation_receipt(target: &Path, units: &BTreeSet<String>) -> Result<(), CiError> {
    let path = target.join(".velnor-invalidated-units");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let temporary = target.join(format!(
        ".velnor-invalidated-units-{}-{nonce}",
        std::process::id()
    ));
    let contents = units.iter().fold(String::new(), |mut contents, unit| {
        contents.push_str(unit);
        contents.push('\n');
        contents
    });
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|e| failure(&temporary, &e))?;
    let result = file
        .write_all(contents.as_bytes())
        .map(|()| drop(file))
        .and_then(|()| fs::rename(&temporary, &path));
    if let Err(error) = result {
        drop(fs::remove_file(&temporary));
        return Err(failure(&temporary, &error));
    }
    Ok(())
}

type PackageId = (String, String, Option<String>);

fn kept_packages(root: &Path, impact: Option<&Impact>) -> BTreeSet<String> {
    let Ok(text) = fs::read_to_string(root.join("Cargo.lock")) else {
        return BTreeSet::new();
    };
    let Ok(lock) = text.parse::<toml::Table>() else {
        return BTreeSet::new();
    };
    let mut names: BTreeMap<String, bool> = BTreeMap::new();
    for package in lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(name) = package.get("name").and_then(toml::Value::as_str) else {
            return BTreeSet::new();
        };
        let text = |key| package.get(key).and_then(toml::Value::as_str);
        let source = text("source");
        let id: PackageId = (
            name.to_owned(),
            text("version").unwrap_or_default().to_owned(),
            source.map(ToOwned::to_owned),
        );
        let keep = match (impact, source) {
            (_, Some(source))
                if ["registry+", "sparse+", "git+"]
                    .iter()
                    .any(|kind| source.starts_with(kind)) =>
            {
                true
            }
            (Some(Impact::Nothing), _) => true,
            (Some(Impact::Unaffected(members)), _) => members.contains(&id),
            (None, _) => false,
        };
        *names.entry(id.0).or_insert(true) &= keep;
    }
    names
        .into_iter()
        .filter_map(|(name, keep)| keep.then_some(name))
        .collect()
}

enum Impact {
    Nothing,
    Unaffected(BTreeSet<PackageId>),
}

fn affected_packages<'a>(
    root: &Path,
    target: &Path,
    differing: impl IntoIterator<Item = &'a str>,
) -> Option<Impact> {
    let checkout = super::report_checkout::read(root).ok()?;
    let facts = velnor_rust::detect(&checkout.checkout.view).ok()?;
    let target = fs::canonicalize(target).ok()?;
    let owner = facts.rust_roots.iter().find(|candidate| {
        fs::canonicalize(checkout.checkout.root.join(candidate.target_dir.as_str()))
            .is_ok_and(|directory| directory == target)
    })?;
    let affected = super::inputs::changed_packages::changed_packages(&facts, owner, differing)?;
    if affected.is_empty() {
        return Some(Impact::Nothing);
    }
    Some(Impact::Unaffected(
        owner
            .members
            .iter()
            .filter(|member| !affected.contains(member.name.as_str()))
            .map(|member| {
                (
                    member.name.to_string(),
                    member.version.clone().unwrap_or_default(),
                    None,
                )
            })
            .collect(),
    ))
}

/// The package that owns a fingerprint directory of Cargo 1.100, `build/<package>/<hash>/fingerprint`.
fn unit_package(path: &Path) -> Option<&str> {
    let mut parents = path.parent()?.ancestors();
    let hash = parents.next()?.file_name()?.to_str()?;
    let package = parents.next()?.file_name()?.to_str()?;
    let build = parents.next()?.file_name()?;
    (path.file_name()? == "fingerprint" && build == "build" && is_hash(hash)).then_some(package)
}

/// The package that owns a `.fingerprint` directory named `<package>-<16 hex digits>`.
fn fingerprint_package(name: &std::ffi::OsStr) -> Option<&str> {
    let (package, hash) = name.to_str()?.rsplit_once('-')?;
    (hash.len() == 16 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(package)
}

fn fingerprints(target: &Path, external: &BTreeSet<String>) -> Result<Vec<PathBuf>, CiError> {
    let mut result = Vec::new();
    for path in super::delta_tree::paths(target)? {
        if let Some(package) = unit_package(&path) {
            if !external.contains(package) {
                let full = target.join(&path);
                if fs::symlink_metadata(&full)
                    .map_err(|e| failure(&full, &e))?
                    .is_dir()
                {
                    result.push(full);
                }
            }
        } else if path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == ".fingerprint")
        {
            if path
                .file_name()
                .and_then(fingerprint_package)
                .is_some_and(|package| external.contains(package))
            {
                continue;
            }
            let full = target.join(&path);
            if fs::symlink_metadata(&full)
                .map_err(|e| failure(&full, &e))?
                .is_dir()
            {
                result.push(full);
            }
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str, files: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("velnor-fresh-{name}-{}", std::process::id()));
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
                .and_then(|()| fs::write(path, "x"))
                .unwrap_or_else(|e| unreachable!("{e}"));
        }
        fs::canonicalize(root).unwrap_or_else(|e| unreachable!("{e}"))
    }

    fn found(root: &Path, external: &[&str]) -> Vec<String> {
        let external = external.iter().map(|name| (*name).to_owned()).collect();
        let mut found: Vec<String> = fingerprints(root, &external)
            .unwrap_or_else(|e| unreachable!("{e}"))
            .iter()
            .map(|path| {
                path.strip_prefix(root)
                    .unwrap_or_else(|_| unreachable!())
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn the_fingerprint_folders_of_cargo_1100_are_invalidated_and_external_packages_kept() {
        let root = tree(
            "new",
            &[
                "debug/build/app/3374f0e803714d87/fingerprint/lib-app",
                "debug/build/app/3374f0e803714d87/out/libapp.rlib",
                "debug/build/dep/5c64b2dee9af80ce/fingerprint/lib-dep",
                "debug/build/dep/33cec232bab789d1/fingerprint/run-build-script-build-script-build",
                "debug/build/dep/33cec232bab789d1/run/stdout",
            ],
        );
        let all = found(&root, &[]);
        let kept = found(&root, &["dep"]);
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(
            all,
            [
                "debug/build/app/3374f0e803714d87/fingerprint",
                "debug/build/dep/33cec232bab789d1/fingerprint",
                "debug/build/dep/5c64b2dee9af80ce/fingerprint",
            ]
        );
        assert_eq!(kept, ["debug/build/app/3374f0e803714d87/fingerprint"]);
    }

    #[test]
    fn the_fingerprint_folders_of_older_cargo_are_still_invalidated() {
        let root = tree(
            "old",
            &[
                "debug/.fingerprint/app-3374f0e803714d87/lib-app",
                "debug/.fingerprint/dep-5c64b2dee9af80ce/lib-dep",
                "debug/deps/libapp-3374f0e803714d87.rlib",
            ],
        );
        let all = found(&root, &[]);
        let kept = found(&root, &["dep"]);
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(kept, ["debug/.fingerprint/app-3374f0e803714d87"]);
    }

    #[test]
    fn an_unreadable_lockfile_keeps_no_fingerprint() {
        let root = tree("lock", &["a/x"]);
        let kept = |text: Option<&str>| {
            let lock = root.join("Cargo.lock");
            match text {
                Some(text) => fs::write(&lock, text).unwrap_or_else(|e| unreachable!("{e}")),
                None => drop(fs::remove_file(&lock)),
            }
            kept_packages(&root, Some(&Impact::Nothing))
        };
        let registry = "[[package]]\nname = \"dep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n";
        assert_eq!(kept(Some(registry)), BTreeSet::from(["dep".to_owned()]));
        let nameless = format!("{registry}\n[[package]]\nversion = \"1.0.0\"\n");
        let results = [kept(Some(&nameless)), kept(Some("[[package")), kept(None)];
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(results.iter().all(BTreeSet::is_empty), "{results:?}");
    }

    #[test]
    fn unreadable_repository_facts_keep_no_local_fingerprint() {
        let root = tree("facts", &["a/x"]);
        let impact = affected_packages(&root, &root, ["app/src/lib.rs"]);
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(impact.is_none());
    }

    #[test]
    fn a_path_package_sharing_a_members_name_keeps_no_fingerprint() {
        let root = tree("collision", &["a/x"]);
        let lock = "[[package]]\nname = \"spare\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"spare\"\nversion = \"0.2.0\"\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n";
        fs::write(root.join("Cargo.lock"), lock).unwrap_or_else(|e| unreachable!("{e}"));
        let id = |name: &str, version: &str| (name.to_owned(), version.to_owned(), None);
        let unaffected = BTreeSet::from([id("spare", "0.1.0"), id("app", "0.1.0")]);
        let kept = kept_packages(&root, Some(&Impact::Unaffected(unaffected)));
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(kept, BTreeSet::from(["app".to_owned()]));
    }

    #[test]
    fn an_outer_receipt_does_not_excuse_a_nested_target_unit() {
        let root = tree(
            "nested",
            &["tests/trybuild/debug/build/app/3374f0e803714d87/fingerprint/lib-app"],
        );
        let unit = root.join("tests/trybuild/debug/build/app/3374f0e803714d87");
        fs::write(
            root.join(".velnor-invalidated-units"),
            "tests/trybuild/debug/build/app/3374f0e803714d87\n",
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
        let excused = invalidated_unit(&unit);
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(!excused);
    }

    #[test]
    fn a_receipt_write_failure_keeps_every_fingerprint() {
        let root = tree("receipt-failure", &["fingerprint/lib-app"]);
        let fingerprint = root.join("fingerprint");
        let missing_target = root.join("missing");
        let result = record_then_remove(
            &missing_target,
            &BTreeSet::new(),
            std::slice::from_ref(&fingerprint),
        );
        let remains = fingerprint.exists();
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(result.is_err());
        assert!(remains);
    }

    #[test]
    fn saving_inputs_removes_the_invalidation_receipt() {
        let root = tree("receipt-save", &[".velnor-invalidated-units"]);
        remove_invalidation_receipt(&root).unwrap_or_else(|e| unreachable!("{e}"));
        let removed = !root.join(".velnor-invalidated-units").exists();
        fs::remove_dir_all(&root).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(removed);
    }
}
