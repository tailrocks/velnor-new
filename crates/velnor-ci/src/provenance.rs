// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod command;

use command::parse_command;

const SCHEMA: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RunProvenance {
    pub schema: u32,
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_cwd: Option<String>,
    pub invocation: String,
    pub config: String,
    pub lock: String,
    pub inventory: String,
    pub manifests: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub binary_manifests: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pending {
    proof: RunProvenance,
    files: Vec<(String, String)>,
}

impl RunProvenance {
    #[must_use]
    pub fn revalidate_checkout(
        &self,
        checkout: &velnor_gen::io::Checkout,
        argv: &[String],
        environment: &BTreeMap<String, String>,
    ) -> bool {
        let Some(cwd) = self.launch_cwd.as_deref() else {
            return false;
        };
        supported_overrides()
            && snapshot_checkout(checkout, Path::new(cwd), argv, environment)
                .is_some_and(|current| self.schema == SCHEMA && *self == current.proof)
    }
}

impl Pending {
    pub(super) fn start(
        root: &Path,
        argv: &[String],
        environment: &BTreeMap<String, String>,
    ) -> Option<Self> {
        supported_overrides()
            .then(|| snapshot(root, argv, environment))
            .flatten()
    }

    pub(super) fn finish(
        self,
        root: &Path,
        argv: &[String],
        environment: &BTreeMap<String, String>,
    ) -> Option<RunProvenance> {
        if !supported_overrides() {
            return None;
        }
        let after = snapshot(root, argv, environment)?;
        same_capture(&self, &after).then_some(self.proof)
    }
}

fn same_capture(before: &Pending, after: &Pending) -> bool {
    before == after
}

fn supported_overrides() -> bool {
    std::env::vars_os().all(|(key, value)| {
        let Some(key) = key.to_str() else {
            return false;
        };
        if key.starts_with("CARGO_") {
            return matches!(
                key,
                "CARGO_HOME" | "CARGO_TARGET_DIR" | "CARGO_CACHE_AUTO_CLEAN_FREQUENCY"
            ) || key.starts_with("CARGO_PROFILE_")
                || key.starts_with("CARGO_TARGET_")
                || matches!(
                    key,
                    "CARGO_BUILD_RUSTC"
                        | "CARGO_BUILD_RUSTC_WRAPPER"
                        | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"
                )
                || matches!(
                    key,
                    "CARGO_BUILD_TARGET" | "CARGO_ENCODED_RUSTFLAGS" | "CARGO_TERM_QUIET"
                );
        }
        if key == "RUSTUP_AUTO_INSTALL" {
            return value == "0";
        }
        if key.starts_with("RUST") {
            return matches!(
                key,
                "RUSTUP_TOOLCHAIN"
                    | "RUSTFLAGS"
                    | "RUSTDOCFLAGS"
                    | "RUSTC"
                    | "RUSTDOC"
                    | "RUSTC_WRAPPER"
                    | "RUSTC_WORKSPACE_WRAPPER"
                    | "RUSTC_BOOTSTRAP"
                    | "RUSTUP_HOME"
            ) || key.starts_with("RUSTC_");
        }
        true
    })
}

fn snapshot(
    root: &Path,
    argv: &[String],
    environment: &BTreeMap<String, String>,
) -> Option<Pending> {
    let checkout = velnor_gen::io::read_recorded_checkout(root).ok()?;
    snapshot_checkout(&checkout, root, argv, environment)
}

fn snapshot_checkout(
    checkout: &velnor_gen::io::Checkout,
    cwd: &Path,
    argv: &[String],
    environment: &BTreeMap<String, String>,
) -> Option<Pending> {
    let command = parse_command(argv)?;
    let cwd = cwd.canonicalize().ok()?;
    if !cwd.starts_with(&checkout.root) {
        return None;
    }
    let (manifest, manifest_path, metadata) = workspace(checkout, &cwd, command.manifest)?;
    let lock = manifest.parent()?.join("Cargo.lock");
    let lock_relative = lock.strip_prefix(&checkout.root).ok()?.to_str()?;
    let cargo_lock = velnor_model::RepoPath::new(lock_relative).ok()?;
    if !checkout.view.tracked_paths.contains(&cargo_lock) {
        return None;
    }
    let lock_bytes = checkout.view.files.get(&cargo_lock)?;
    let lock_text = std::str::from_utf8(lock_bytes).ok()?;
    let workspace = command.package.is_none();
    let selected = command.package;
    let (mut closure, binary_manifests) =
        binary_manifests(&checkout.view, metadata, workspace, selected, lock_text)?;
    closure.insert(manifest_path);
    let inventory_bytes = checkout.view.files.get(&velnor_rust::METADATA_PATH)?;
    let mut manifests = Vec::new();
    for manifest in closure {
        let bytes = checkout.view.files.get(&manifest)?;
        manifests.push((manifest.as_str().to_owned(), digest(bytes)));
    }
    manifests.sort();
    crate::io::build_inputs::repository_profile(&checkout.root).ok()?;
    let config = cargo_config_digest(&cwd)?;
    let inventory = digest(inventory_bytes);
    let lock = digest(lock_bytes);
    let mut resolved = environment.clone();
    for (key, value) in std::env::vars_os() {
        let key = key.into_string().ok()?;
        if (key.starts_with("CARGO_") || key.starts_with("RUST")) && key != "CARGO_TERM_QUIET" {
            resolved.insert(key, value.into_string().ok()?);
        }
    }
    let invocation = fingerprint(argv, &resolved);
    let files = std::iter::once((cargo_lock.as_str().to_owned(), lock.clone()))
        .chain(std::iter::once((
            velnor_rust::METADATA_PATH.as_str().to_owned(),
            inventory.clone(),
        )))
        .chain(manifests.iter().cloned())
        .collect();
    let mut proof = RunProvenance {
        schema: SCHEMA,
        digest: String::new(),
        launch_cwd: Some(cwd.to_str()?.to_owned()),
        invocation,
        config,
        lock,
        inventory,
        manifests,
        binary_manifests,
    };
    proof.digest = proof_digest(&proof);
    Some(Pending { proof, files })
}

pub(super) fn verified_workspace<'a>(
    proof: &RunProvenance,
    checkout: &'a velnor_gen::io::Checkout,
    argv: &[String],
    environment: &BTreeMap<String, String>,
) -> Option<&'a velnor_model::RustMetadata> {
    if !proof.revalidate_checkout(checkout, argv, environment) {
        return None;
    }
    let cwd = Path::new(proof.launch_cwd.as_deref()?)
        .canonicalize()
        .ok()?;
    let command = parse_command(argv)?;
    workspace(checkout, &cwd, command.manifest).map(|(_, _, metadata)| metadata)
}

fn workspace<'a>(
    checkout: &'a velnor_gen::io::Checkout,
    cwd: &Path,
    requested: Option<&str>,
) -> Option<(
    std::path::PathBuf,
    velnor_model::RepoPath,
    &'a velnor_model::RustMetadata,
)> {
    let manifest = if let Some(path) = requested {
        cwd.join(path).canonicalize().ok()?
    } else {
        cwd.ancestors()
            .take_while(|path| path.starts_with(&checkout.root))
            .map(|path| path.join("Cargo.toml"))
            .find(|path| path.is_file())?
            .canonicalize()
            .ok()?
    };
    let relative = manifest.strip_prefix(&checkout.root).ok()?.to_str()?;
    let manifest_path = velnor_model::RepoPath::new(relative).ok()?;
    if !checkout.view.tracked_paths.contains(&manifest_path) {
        return None;
    }
    let metadata = checkout.view.rust_metadata.get(&manifest_path)?;
    Some((manifest, manifest_path, metadata))
}

fn binary_manifests(
    view: &velnor_model::RepoView,
    metadata: &velnor_model::RustMetadata,
    workspace: bool,
    selected: Option<&str>,
    lock_text: &str,
) -> Option<(BTreeSet<velnor_model::RepoPath>, Vec<String>)> {
    let mut closure = BTreeSet::new();
    let mut binary_manifests = Vec::new();
    for package in &metadata.members {
        if workspace
            && !package
                .targets
                .iter()
                .any(|target| target.kinds.contains(&velnor_model::TargetKind::Bin))
        {
            continue;
        }
        if selected.is_some_and(|name| name != package.name.as_str()) {
            continue;
        }
        if metadata
            .members
            .iter()
            .filter(|other| other.name == package.name || other.manifest == package.manifest)
            .count()
            != 1
        {
            continue;
        }
        let Some(reachable) = velnor_rust::prove_local_dependency_closure(
            lock_text,
            &package.manifest,
            &metadata.members,
        ) else {
            continue;
        };
        if reachable.is_empty()
            || reachable
                .iter()
                .any(|path| !view.tracked_paths.contains(path) || !view.files.contains_key(path))
        {
            continue;
        }
        closure.extend(reachable);
        binary_manifests.push(package.manifest.as_str().to_owned());
    }
    if binary_manifests.is_empty() {
        return None;
    }
    binary_manifests.sort();
    Some((closure, binary_manifests))
}

fn cargo_config_digest(cwd: &Path) -> Option<String> {
    let mut folders: Vec<_> = cwd.ancestors().map(|path| path.join(".cargo")).collect();
    let home = std::env::var_os("CARGO_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|path| std::path::PathBuf::from(path).join(".cargo"))
        });
    if let Some(home) = home {
        let home = if home.is_absolute() {
            home
        } else {
            cwd.join(home)
        };
        if !folders.contains(&home) {
            folders.push(home);
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-cargo-config-v2\0");
    for folder in folders {
        for name in ["config", "config.toml"] {
            let path = folder.join(name);
            match std::fs::read(&path) {
                Ok(bytes) => {
                    let key = velnor_model::RepoPath::new(".cargo/config").ok()?;
                    velnor_rust::repo_profile(&BTreeMap::from([(key, bytes.clone())])).ok()?;
                    field(&mut hasher, path.to_str()?.as_bytes());
                    field(&mut hasher, &bytes);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return None,
            }
        }
    }
    Some(hex(hasher.finalize().as_slice()))
}

fn fingerprint(argv: &[String], environment: &BTreeMap<String, String>) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-cargo-invocation-v1\0");
    for value in argv {
        field(&mut hasher, value.as_bytes());
    }
    for (key, value) in environment {
        field(&mut hasher, key.as_bytes());
        field(&mut hasher, value.as_bytes());
    }
    hex(hasher.finalize().as_slice())
}

fn proof_digest(proof: &RunProvenance) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-run-provenance-v1\0");
    hasher.update(proof.schema.to_be_bytes());
    field(
        &mut hasher,
        proof.launch_cwd.as_deref().unwrap_or("").as_bytes(),
    );
    for value in [
        &proof.invocation,
        &proof.config,
        &proof.lock,
        &proof.inventory,
    ] {
        field(&mut hasher, value.as_bytes());
    }
    for (path, hash) in &proof.manifests {
        field(&mut hasher, path.as_bytes());
        field(&mut hasher, hash.as_bytes());
    }
    for path in &proof.binary_manifests {
        field(&mut hasher, path.as_bytes());
    }
    hex(hasher.finalize().as_slice())
}

fn digest(bytes: &[u8]) -> String {
    hex(Sha256::digest(bytes).as_slice())
}

fn field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_be_bytes());
    hasher.update(bytes);
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}

#[cfg(test)]
#[path = "provenance/tests.rs"]
mod tests;
