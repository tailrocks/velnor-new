// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Read;
use std::path::Path;
use velnor_model::helper_gates::INPUTS_IDENTITY_HELPER;

use serde::{Deserialize, Serialize};
use velnor_gen::io::read_checkout;
use velnor_rust::{detect, inputs_lock_text, parse_inputs_lock};

use super::{AuditOptions, failed, observe_inputs};
use crate::error::CiError;
use velnor_model::CompileInputs;

const FORMAT_VERSION: u32 = 1;
pub const MAX_LINT_READS_BYTES: usize = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    format_version: u32,
    repository: String,
    run_id: String,
    run_attempt: String,
    root: String,
    head: String,
    reads: String,
}

struct RunIdentity {
    repository: String,
    run_id: String,
    run_attempt: String,
    root: String,
    head: String,
}

pub fn export_lint_reads(
    directory: &Path,
    root: &str,
    output: &Path,
    max_directory_entries: usize,
) -> Result<String, CiError> {
    let identity = run_identity(root)?;
    let checkout = read_checkout(directory).map_err(|error| failed(&error))?;
    let facts = detect(&checkout.view).map_err(|error| failed(&error))?;
    let options = AuditOptions {
        root: Some(root.to_owned()),
        max_directory_entries,
        ..AuditOptions::default()
    };
    let (audit, _) = observe_inputs(&checkout, &facts, directory, &options, false)?;
    let manifest = Manifest {
        format_version: FORMAT_VERSION,
        repository: identity.repository,
        run_id: identity.run_id,
        run_attempt: identity.run_attempt,
        root: identity.root,
        head: identity.head,
        reads: inputs_lock_text(
            &audit.found,
            facts
                .helper
                .as_ref()
                .is_some_and(|helper| helper.version().at_least(INPUTS_IDENTITY_HELPER)),
        ),
    };
    let bytes = serde_json::to_vec(&manifest)
        .map_err(|error| CiError::new(format!("cannot encode lint-reads manifest: {error}")))?;
    check_export_size(&bytes)?;
    if let Some(parent) = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|error| {
            CiError::new(format!("cannot create {}: {error}", parent.display()))
        })?;
    }
    fs::write(output, bytes)
        .map_err(|error| CiError::new(format!("cannot write {}: {error}", output.display())))?;
    Ok(format!("wrote lint-reads manifest: {}\n", output.display()))
}

fn check_export_size(bytes: &[u8]) -> Result<(), CiError> {
    if bytes.len() > MAX_LINT_READS_BYTES {
        return Err(CiError::new(format!(
            "lint-reads manifest is {} bytes; limit is {} bytes",
            bytes.len(),
            MAX_LINT_READS_BYTES
        )));
    }
    Ok(())
}

pub(super) fn load(path: &Path, root: Option<&str>) -> Result<CompileInputs, CiError> {
    let root = root.ok_or_else(|| CiError::new("--lint-reads requires --root"))?;
    if path.is_dir() {
        return load_latest(path, root);
    }
    let expected = run_identity(root)?;
    let manifest = read_manifest(path)?;
    validate_identity(&manifest, &expected)?;
    parse_inputs_lock(manifest.reads.as_bytes())
        .map_err(|error| CiError::new(format!("malformed reads in lint-reads manifest: {error}")))
}

fn load_latest(directory: &Path, root: &str) -> Result<CompileInputs, CiError> {
    let expected = run_identity(root)?;
    let mut manifests = Vec::new();
    let entries = fs::read_dir(directory).map_err(|error| {
        CiError::new(format!(
            "cannot read lint-reads directory {}: {error}",
            directory.display()
        ))
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            CiError::new(format!(
                "cannot read lint-reads directory {}: {error}",
                directory.display()
            ))
        })?;
        let path = entry.path();
        if path.is_dir() {
            let nested = path.join("velnor-lint-reads.json");
            if nested.is_file() {
                manifests.push(nested);
            }
        } else if path.is_file() {
            manifests.push(path);
        }
    }
    let mut selected: Option<(u64, Manifest)> = None;
    for path in manifests {
        let manifest = read_manifest(&path)?;
        validate_identity(&manifest, &expected)?;
        let attempt = manifest
            .run_attempt
            .parse::<u64>()
            .map_err(|_| CiError::new("lint-reads manifest run attempt is invalid"))?;
        let current = expected
            .run_attempt
            .parse::<u64>()
            .map_err(|_| CiError::new("GITHUB_RUN_ATTEMPT is invalid"))?;
        if attempt > current {
            return Err(CiError::new(
                "lint-reads manifest run attempt is greater than this run",
            ));
        }
        if selected.as_ref().is_none_or(|(best, _)| attempt > *best) {
            selected = Some((attempt, manifest));
        }
    }
    let (_, manifest) =
        selected.ok_or_else(|| CiError::new("no valid lint-reads manifest was downloaded"))?;
    parse_inputs_lock(manifest.reads.as_bytes())
        .map_err(|error| CiError::new(format!("malformed reads in lint-reads manifest: {error}")))
}

fn read_manifest(path: &Path) -> Result<Manifest, CiError> {
    let file = fs::File::open(path).map_err(|error| {
        CiError::new(format!(
            "cannot read lint-reads manifest {}: {error}",
            path.display()
        ))
    })?;
    let mut bytes = Vec::new();
    file.take(MAX_LINT_READS_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            CiError::new(format!(
                "cannot read lint-reads manifest {}: {error}",
                path.display()
            ))
        })?;
    if bytes.len() > MAX_LINT_READS_BYTES {
        return Err(CiError::new(format!(
            "lint-reads manifest {} exceeds the {} byte limit (read at least {} bytes)",
            path.display(),
            MAX_LINT_READS_BYTES,
            bytes.len()
        )));
    }
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|error| {
        CiError::new(format!(
            "malformed lint-reads manifest {}: {error}",
            path.display()
        ))
    })?;
    if manifest.format_version != FORMAT_VERSION {
        return Err(CiError::new(format!(
            "unsupported lint-reads manifest version {}",
            manifest.format_version
        )));
    }
    Ok(manifest)
}

fn validate_identity(manifest: &Manifest, expected: &RunIdentity) -> Result<(), CiError> {
    for (field, actual, expected) in [
        ("repository", &manifest.repository, &expected.repository),
        ("run id", &manifest.run_id, &expected.run_id),
        ("root", &manifest.root, &expected.root),
        ("head commit", &manifest.head, &expected.head),
    ] {
        if actual != expected {
            return Err(CiError::new(format!(
                "lint-reads manifest {field} does not match this run"
            )));
        }
    }
    let attempt = manifest
        .run_attempt
        .parse::<u64>()
        .map_err(|_| CiError::new("lint-reads manifest run attempt is invalid"))?;
    let current = expected
        .run_attempt
        .parse::<u64>()
        .map_err(|_| CiError::new("GITHUB_RUN_ATTEMPT is invalid"))?;
    if attempt > current {
        return Err(CiError::new(
            "lint-reads manifest run attempt is greater than this run",
        ));
    }
    Ok(())
}

fn run_identity(root: &str) -> Result<RunIdentity, CiError> {
    if root.is_empty() {
        return Err(CiError::new("lint-reads root must not be empty"));
    }
    Ok(RunIdentity {
        repository: required_environment("GITHUB_REPOSITORY")?,
        run_id: required_environment("GITHUB_RUN_ID")?,
        run_attempt: required_environment("GITHUB_RUN_ATTEMPT")?,
        root: root.to_owned(),
        head: required_environment("GITHUB_SHA")?,
    })
}

fn required_environment(name: &str) -> Result<String, CiError> {
    std::env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| CiError::new(format!("{name} is required for lint-reads manifests")))
}

#[cfg(test)]
mod tests {
    use super::{MAX_LINT_READS_BYTES, check_export_size};

    #[test]
    fn export_size_accepts_limit_and_refuses_limit_plus_one() {
        let at_limit = vec![0; MAX_LINT_READS_BYTES];
        assert!(check_export_size(&at_limit).is_ok());

        let over_limit = vec![0; MAX_LINT_READS_BYTES + 1];
        let error = match check_export_size(&over_limit) {
            Err(error) => error.to_string(),
            Ok(()) => panic!("over-limit manifest was accepted"),
        };
        assert!(error.contains(&format!("{} bytes", MAX_LINT_READS_BYTES + 1)));
        assert!(error.contains(&format!("limit is {MAX_LINT_READS_BYTES} bytes")));
    }
}
