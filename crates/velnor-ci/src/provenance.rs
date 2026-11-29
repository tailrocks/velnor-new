// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RunProvenance {
    pub schema: u32,
    pub digest: String,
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
    pub fn revalidate(
        &self,
        root: &Path,
        argv: &[String],
        environment: &BTreeMap<String, String>,
    ) -> bool {
        let Some(current) = snapshot(root, argv, environment) else {
            return false;
        };
        self.schema == SCHEMA
            && self.invocation == current.proof.invocation
            && self.config == current.proof.config
            && self.lock == current.proof.lock
            && self.inventory == current.proof.inventory
            && self.manifests == current.proof.manifests
            && self.binary_manifests == current.proof.binary_manifests
            && self.digest == current.proof.digest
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
    std::env::vars_os().all(|(key, _)| {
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
    let workspace = workspace_clippy(argv);
    if !workspace && !locked_check(argv) {
        return None;
    }
    let checkout = velnor_gen::io::read_recorded_checkout(root).ok()?;
    let metadata = if workspace {
        checkout
            .view
            .rust_metadata
            .get(&velnor_model::RepoPath::new("Cargo.toml").ok()?)?
    } else {
        checkout.view.rust_metadata.values().next()?
    };
    let cargo_lock = velnor_model::RepoPath::new("Cargo.lock").ok()?;
    let lock_bytes = checkout.view.files.get(&cargo_lock)?;
    let lock_text = std::str::from_utf8(lock_bytes).ok()?;
    let selected = if workspace {
        None
    } else {
        Some(package_argument(argv)?)
    };
    let (closure, binary_manifests) =
        binary_manifests(&checkout.view, metadata, workspace, selected, lock_text)?;
    let inventory_bytes = checkout.view.files.get(&velnor_rust::METADATA_PATH)?;
    let mut manifests = Vec::new();
    for manifest in closure {
        let bytes = checkout.view.files.get(&manifest)?;
        manifests.push((manifest.as_str().to_owned(), digest(bytes)));
    }
    manifests.sort();
    let config = crate::io::build_inputs::repository_profile(&checkout.root).ok()?;
    let config = digest(config.as_bytes());
    let inventory = digest(inventory_bytes);
    let lock = digest(lock_bytes);
    let mut resolved = environment.clone();
    for key in ["CARGO_HOME", "CARGO_TARGET_DIR", "RUSTUP_HOME"] {
        if let Some(value) = std::env::var_os(key) {
            resolved.insert(key.to_owned(), value.into_string().ok()?);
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

pub(super) fn workspace_clippy(argv: &[String]) -> bool {
    let program = argv
        .first()
        .and_then(|value| Path::new(value).file_name())
        .and_then(|value| value.to_str());
    if program != Some("cargo-clippy") {
        return false;
    }
    let words: Vec<&str> = argv.iter().skip(1).map(String::as_str).collect();
    let Some(mut tail) =
        words.strip_prefix(&["clippy", "--workspace", "--all-targets", "--locked"])
    else {
        return false;
    };
    if tail.first() == Some(&"--message-format=json-render-diagnostics") {
        tail = &tail[1..];
    }
    if let ["--features", value, rest @ ..] = tail {
        if value.is_empty() || value.starts_with('-') {
            return false;
        }
        tail = rest;
    }
    tail == ["--", "-D", "warnings"]
}

fn locked_check(argv: &[String]) -> bool {
    let program = argv
        .first()
        .and_then(|value| Path::new(value).file_name())
        .and_then(|value| value.to_str());
    program.is_some_and(|value| value == "cargo" || value.starts_with("cargo-"))
        && argv.iter().any(|value| value == "check")
        && argv
            .iter()
            .any(|value| value == "--locked" || value == "--frozen")
}

fn package_argument(argv: &[String]) -> Option<&str> {
    let mut arguments = argv
        .iter()
        .skip(1)
        .take_while(|value| value.as_str() != "--");
    while let Some(value) = arguments.next() {
        if let Some(name) = value
            .strip_prefix("--package=")
            .or_else(|| value.strip_prefix("-p="))
        {
            return Some(name);
        }
        if value == "--package" || value == "-p" {
            return arguments.next().map(String::as_str);
        }
    }
    None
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
