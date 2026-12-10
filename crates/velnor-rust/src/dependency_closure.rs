// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeSet, VecDeque};

use velnor_model::{RepoPath, RustPackage};

use crate::cargo_lock::{CargoLock, Package};
use crate::public_git::pinned_github;

#[must_use]
pub fn prove_local_dependency_closure(
    lock_text: &str,
    package_manifest: &RepoPath,
    inventory: &[RustPackage],
) -> Option<BTreeSet<RepoPath>> {
    let lock = CargoLock::parse(lock_text).ok()?;
    if lock.patch.is_some() {
        return None;
    }
    let package = unique_manifest(inventory, package_manifest)?;
    let start = unique_locked(
        &lock.packages,
        package.name.as_str(),
        package.version.as_deref()?,
    )?;
    let mut reached = BTreeSet::new();
    let mut pending = VecDeque::from([start]);
    while let Some(index) = pending.pop_front() {
        if !reached.insert(index) {
            continue;
        }
        let locked = lock.packages.get(index)?;
        if locked
            .source
            .as_deref()
            .is_some_and(|source| !supported_remote_source(source))
        {
            return None;
        }
        if locked.source.is_none() {
            let local = unique_inventory(inventory, &locked.name, &locked.version)?;
            verify_declared_paths(local, &lock.packages, index, inventory)?;
        }
        for dependency in &locked.dependencies {
            pending.push_back(*dependency);
        }
    }
    Some(
        reached
            .into_iter()
            .filter_map(|index| lock.packages.get(index))
            .filter(|package| package.source.is_none())
            .filter_map(|package| unique_inventory(inventory, &package.name, &package.version))
            .map(|package| package.manifest.clone())
            .collect(),
    )
}

fn supported_remote_source(source: &str) -> bool {
    source == "registry+https://github.com/rust-lang/crates.io-index"
        || source.starts_with("sparse+https://index.crates.io/")
        || pinned_github(source).is_some()
}

fn unique_manifest<'a>(
    inventory: &'a [RustPackage],
    manifest: &RepoPath,
) -> Option<&'a RustPackage> {
    let mut matches = inventory
        .iter()
        .filter(|package| package.manifest == *manifest);
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

fn unique_inventory<'a>(
    inventory: &'a [RustPackage],
    name: &str,
    version: &str,
) -> Option<&'a RustPackage> {
    let mut matches = inventory.iter().filter(|package| {
        package.name.as_str() == name && package.version.as_deref() == Some(version)
    });
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

fn unique_locked(packages: &[Package], name: &str, version: &str) -> Option<usize> {
    let mut matches = packages.iter().enumerate().filter(|(_, package)| {
        package.name == name && package.version == version && package.source.is_none()
    });
    let (index, _) = matches.next()?;
    matches.next().is_none().then_some(index)
}

fn verify_declared_paths(
    local: &RustPackage,
    packages: &[Package],
    index: usize,
    inventory: &[RustPackage],
) -> Option<()> {
    let locked = packages.get(index)?;
    for dependency in local
        .dependencies
        .iter()
        .filter(|dependency| dependency.manifest.is_some())
    {
        let manifest = dependency.manifest.as_ref()?;
        let target = unique_manifest(inventory, manifest)?;
        let target_version = target.version.as_deref()?;
        let mut matches = locked
            .dependencies
            .iter()
            .filter_map(|child| packages.get(*child))
            .filter(|child| {
                child.source.is_none()
                    && child.name == target.name.as_str()
                    && child.version == target_version
            });
        let found = matches.next()?;
        if matches.next().is_some()
            || unique_inventory(inventory, &found.name, &found.version)?.manifest != *manifest
        {
            return None;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::prove_local_dependency_closure;
    use std::collections::BTreeSet;
    use velnor_model::{PackageDependency, PackageName, RepoPath, RustPackage};

    fn package(
        name: &'static str,
        version: &str,
        manifest: &'static str,
        dependencies: Vec<PackageDependency>,
    ) -> RustPackage {
        RustPackage {
            name: PackageName::from_static(name),
            version: Some(version.to_owned()),
            manifest: RepoPath::from_static(manifest),
            dependencies,
            targets: Vec::new(),
            features: Vec::new(),
        }
    }

    fn path_dependency(name: &'static str, manifest: &'static str) -> PackageDependency {
        PackageDependency {
            name: PackageName::from_static(name),
            kind: velnor_model::DependencyKind::Normal,
            platform: None,
            optional: false,
            manifest: Some(RepoPath::from_static(manifest)),
            features: Vec::new(),
            rename: None,
        }
    }

    #[test]
    fn resolves_a_unique_transitive_local_path_chain() {
        let inventory = vec![
            package(
                "app",
                "1.0.0",
                "app/Cargo.toml",
                vec![path_dependency("leaf", "leaf/Cargo.toml")],
            ),
            package("leaf", "2.0.0", "leaf/Cargo.toml", Vec::new()),
        ];
        let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"leaf 2.0.0\"]\n\n[[package]]\nname = \"leaf\"\nversion = \"2.0.0\"\n";
        let expected = [
            RepoPath::from_static("app/Cargo.toml"),
            RepoPath::from_static("leaf/Cargo.toml"),
        ]
        .into_iter()
        .collect::<BTreeSet<_>>();
        assert_eq!(
            prove_local_dependency_closure(
                lock,
                &RepoPath::from_static("app/Cargo.toml"),
                &inventory,
            ),
            Some(expected)
        );
    }

    #[test]
    fn rejects_missing_ambiguous_and_unrecorded_local_evidence() {
        let app = package("app", "1.0.0", "app/Cargo.toml", Vec::new());
        let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\n";
        let manifest = RepoPath::from_static("app/Cargo.toml");
        assert_eq!(
            prove_local_dependency_closure("bad", &manifest, std::slice::from_ref(&app)),
            None
        );
        assert_eq!(
            prove_local_dependency_closure(lock, &manifest, &[app.clone(), app.clone()]),
            None
        );
        let unknown = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"leaf 2.0.0\"]\n\n[[package]]\nname = \"leaf\"\nversion = \"2.0.0\"\n";
        assert_eq!(
            prove_local_dependency_closure(unknown, &manifest, &[app]),
            None
        );
    }

    #[test]
    fn rejects_declared_path_edges_without_an_exact_lock_match() {
        let inventory = vec![
            package(
                "app",
                "1.0.0",
                "app/Cargo.toml",
                vec![path_dependency("leaf", "leaf/Cargo.toml")],
            ),
            package("leaf", "2.0.0", "leaf/Cargo.toml", Vec::new()),
        ];
        let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"leaf\"\nversion = \"2.0.0\"\n";
        assert_eq!(
            prove_local_dependency_closure(
                lock,
                &RepoPath::from_static("app/Cargo.toml"),
                &inventory
            ),
            None
        );
    }

    #[test]
    fn rejects_lockfiles_with_patch_evidence() {
        let inventory = vec![package("app", "1.0.0", "app/Cargo.toml", Vec::new())];
        let lock = "version = 4\n\n[patch]\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\n";
        assert_eq!(
            prove_local_dependency_closure(
                lock,
                &RepoPath::from_static("app/Cargo.toml"),
                &inventory
            ),
            None
        );
    }

    #[test]
    fn traverses_managed_registry_edges_without_treating_them_as_local() {
        let inventory = vec![package("app", "1.0.0", "app/Cargo.toml", Vec::new())];
        let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"serde 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"0123456789abcdef\"\n";
        assert_eq!(
            prove_local_dependency_closure(
                lock,
                &RepoPath::from_static("app/Cargo.toml"),
                &inventory,
            ),
            Some(
                [RepoPath::from_static("app/Cargo.toml")]
                    .into_iter()
                    .collect()
            )
        );
    }

    #[test]
    fn rejects_unmanaged_registry_sources() {
        let inventory = vec![package("app", "1.0.0", "app/Cargo.toml", Vec::new())];
        let lock = "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"serde 1.0.0 (registry+https://registry.example/index)\"]\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+https://registry.example/index\"\n";
        assert_eq!(
            prove_local_dependency_closure(
                lock,
                &RepoPath::from_static("app/Cargo.toml"),
                &inventory,
            ),
            None
        );
    }

    const PINNED: &str = "git+https://github.com/tailrocks/schemalane?rev=2208dbc#2208dbc0123456789abcdef0123456789abcdef0";

    fn git_lock(source: &str) -> String {
        format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"schemalane-core 0.1.0 ({source})\"]\n\n[[package]]\nname = \"schemalane-core\"\nversion = \"0.1.0\"\nsource = \"{source}\"\n"
        )
    }

    fn git_closure(source: &str) -> Option<BTreeSet<RepoPath>> {
        let inventory = vec![package("app", "1.0.0", "app/Cargo.toml", Vec::new())];
        prove_local_dependency_closure(
            &git_lock(source),
            &RepoPath::from_static("app/Cargo.toml"),
            &inventory,
        )
    }

    #[test]
    fn admits_git_sources_pinned_to_a_full_commit() {
        assert_eq!(
            git_closure(PINNED),
            Some(
                [RepoPath::from_static("app/Cargo.toml")]
                    .into_iter()
                    .collect()
            )
        );
    }

    #[test]
    fn rejects_git_sources_without_a_full_commit_or_on_other_hosts() {
        for source in [
            "git+https://github.com/tailrocks/schemalane?branch=main",
            "git+https://github.com/tailrocks/schemalane?tag=v1",
            "git+https://github.com/tailrocks/schemalane#2208dbc",
            "git+https://github.com/tailrocks/schemalane#2208DBC0123456789ABCDEF0123456789ABCDEF0",
            "git+https://gitlab.com/tailrocks/schemalane#2208dbc0123456789abcdef0123456789abcdef0",
            "git+ssh://git@github.com/tailrocks/schemalane#2208dbc0123456789abcdef0123456789abcdef0",
            "git+https://github.com.evil/tailrocks/schemalane#2208dbc0123456789abcdef0123456789abcdef0",
            "git+https://github.com/tailrocks/schemalane/extra#2208dbc0123456789abcdef0123456789abcdef0",
            "git+https://github.com/tailrocks/schemalane#2208dbc0123456789abcdef0123456789abcdef01",
            "git+https://github.com/tailrocks/schemalane#",
            "git+https://github.com/tailrocks/schemalane",
            "https://github.com/tailrocks/schemalane#2208dbc0123456789abcdef0123456789abcdef0",
            "path+file:///tmp/schemalane",
        ] {
            assert_eq!(git_closure(source), None, "{source}");
        }
    }

    #[test]
    fn admits_branch_qualified_and_dot_git_sources_pinned_to_a_full_commit() {
        for source in [
            "git+https://github.com/tailrocks/schemalane?branch=main#2208dbc0123456789abcdef0123456789abcdef0",
            "git+https://github.com/tailrocks/schemalane.git#2208dbc0123456789abcdef0123456789abcdef0",
        ] {
            assert!(git_closure(source).is_some(), "{source}");
        }
    }

    const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

    fn nested_git_closure(child_source: &str) -> Option<BTreeSet<RepoPath>> {
        let lock = format!(
            "version = 4\n\n[[package]]\nname = \"app\"\nversion = \"1.0.0\"\ndependencies = [\"schemalane-core 0.1.0 ({PINNED})\"]\n\n[[package]]\nname = \"schemalane-core\"\nversion = \"0.1.0\"\nsource = \"{PINNED}\"\ndependencies = [\"child 2.0.0 ({child_source})\"]\n\n[[package]]\nname = \"child\"\nversion = \"2.0.0\"\nsource = \"{child_source}\"\n"
        );
        let inventory = vec![package("app", "1.0.0", "app/Cargo.toml", Vec::new())];
        prove_local_dependency_closure(&lock, &RepoPath::from_static("app/Cargo.toml"), &inventory)
    }

    #[test]
    fn follows_the_dependencies_of_a_pinned_git_package() {
        assert_eq!(
            nested_git_closure(REGISTRY),
            Some(
                [RepoPath::from_static("app/Cargo.toml")]
                    .into_iter()
                    .collect()
            )
        );
        for child in [
            "git+https://gitlab.com/tailrocks/child#2208dbc0123456789abcdef0123456789abcdef0",
            "git+https://github.com/tailrocks/child?rev=2208dbc#2208dbc",
            "registry+https://registry.example/index",
        ] {
            assert_eq!(nested_git_closure(child), None, "{child}");
        }
    }
}
