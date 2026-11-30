// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod command;
mod environment;
mod mirror;

use command::parse_command;
pub(crate) use command::{direct_named_check, native_argv};
pub use mirror::MirrorIdentity;

const SCHEMA: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RunProvenance {
    pub schema: u32,
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_cwd: Option<String>,
    pub invocation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cargo_home: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<MirrorIdentity>,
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
        let (Some(projection), Some(home)) = (&self.projection, &self.cargo_home) else {
            return false;
        };
        self.mirror
            .as_ref()
            .is_none_or(|_| crate::io::managed_provenance::resolve().as_ref() == Some(&self.mirror))
            && self.schema == SCHEMA
            && self.invocation == fingerprint(argv, environment, projection)
            && snapshot_checkout(
                checkout,
                Path::new(cwd),
                argv,
                environment,
                projection,
                Path::new(home),
                self.mirror.as_ref(),
            )
            .is_some_and(|current| self.schema == SCHEMA && *self == current.proof)
    }
}

impl Pending {
    pub(super) fn start(
        root: &Path,
        argv: &[String],
        environment: &BTreeMap<String, String>,
    ) -> Option<Self> {
        let mirror = crate::io::managed_provenance::resolve()?;
        let (projection, home) = environment::capture(root, mirror.is_some())?;
        snapshot(root, argv, environment, &projection, &home, mirror.as_ref())
    }

    pub(super) fn finish(
        self,
        root: &Path,
        argv: &[String],
        environment: &BTreeMap<String, String>,
    ) -> Option<RunProvenance> {
        let mirror = crate::io::managed_provenance::resolve()?;
        let (projection, home) = environment::capture(root, mirror.is_some())?;
        let after = snapshot(root, argv, environment, &projection, &home, mirror.as_ref())?;
        same_capture(&self, &after).then_some(self.proof)
    }
}

fn same_capture(before: &Pending, after: &Pending) -> bool {
    before == after
}

fn snapshot(
    root: &Path,
    argv: &[String],
    environment: &BTreeMap<String, String>,
    projection: &str,
    home: &Path,
    mirror: Option<&MirrorIdentity>,
) -> Option<Pending> {
    let checkout = velnor_gen::io::read_recorded_checkout(root).ok()?;
    crate::io::build_inputs::repository_profile(&checkout.root).ok()?;
    snapshot_checkout(&checkout, root, argv, environment, projection, home, mirror)
}

fn snapshot_checkout(
    checkout: &velnor_gen::io::Checkout,
    cwd: &Path,
    argv: &[String],
    environment: &BTreeMap<String, String>,
    projection: &str,
    home: &Path,
    mirror: Option<&MirrorIdentity>,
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
    crate::io::build_inputs::repository_profile_with_home(&checkout.root, Some(home), false)
        .ok()?;
    let config = cargo_config_digest(&cwd, home)?;
    let inventory = digest(inventory_bytes);
    let lock = digest(lock_bytes);
    let invocation = fingerprint(argv, environment, projection);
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
        projection: Some(projection.to_owned()),
        cargo_home: Some(home.to_str()?.to_owned()),
        mirror: mirror.cloned(),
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
    recorded_root: &Path,
) -> Option<&'a velnor_model::RustMetadata> {
    if !proof.revalidate_checkout(checkout, argv, environment) {
        return None;
    }
    let cwd = Path::new(proof.launch_cwd.as_deref()?)
        .canonicalize()
        .ok()?;
    let command = parse_command(argv)?;
    let (manifest, _, metadata) = workspace(checkout, &cwd, command.manifest)?;
    let root = recorded_root.canonicalize().ok()?;
    (Some(root.as_path()) == manifest.parent()).then_some(metadata)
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

fn cargo_config_digest(cwd: &Path, home: &Path) -> Option<String> {
    let mut folders: Vec<_> = cwd.ancestors().map(|path| path.join(".cargo")).collect();
    {
        let home = home.to_path_buf();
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
                    if !velnor_rust::cacheable_config(std::str::from_utf8(&bytes).ok()?).ok()? {
                        return None;
                    }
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

fn fingerprint(
    argv: &[String],
    environment: &BTreeMap<String, String>,
    projection: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"velnor-cargo-invocation-v2\0");
    field(&mut hasher, projection.as_bytes());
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
    field(
        &mut hasher,
        proof.projection.as_deref().unwrap_or("").as_bytes(),
    );
    field(
        &mut hasher,
        proof.cargo_home.as_deref().unwrap_or("").as_bytes(),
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
    mirror::hash(&mut hasher, proof.mirror.as_ref());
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
