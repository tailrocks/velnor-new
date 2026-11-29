// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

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
    for path in fingerprints {
        safe_path(&path)?;
        super::delta_tree::remove_node(&path)?;
    }
    Ok(removed)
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
}
