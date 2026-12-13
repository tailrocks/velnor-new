// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use x25519_dalek::StaticSecret;
use zeroize::Zeroizing;

use crate::cli::SourcesKeygenArgs;
use crate::error::CiError;
use crate::handoff::decode_hex;
use crate::handoff_crypto::{public_of, random_secret};
use crate::handoff_recipients::encode_public;
use crate::io::release_assets::hex;

const KEY_DIRECTORY: &str = "velnor-sources-key";
const PRIVATE_FILE: &str = "private.key";

fn private_path(temp: &Path) -> PathBuf {
    temp.join(KEY_DIRECTORY).join(PRIVATE_FILE)
}

pub(super) fn run(_args: &SourcesKeygenArgs) -> Result<String, CiError> {
    let temp = super::runner_temp()?;
    let secret = match load_private(&temp) {
        Ok(secret) => secret,
        Err(_) => create_private(&temp)?,
    };
    let line = format!("public={}\n", encode_public(&public_of(&secret)));
    crate::io::append_to("GITHUB_OUTPUT", &line)?;
    Ok(line)
}

pub(super) fn load_private(temp: &Path) -> Result<StaticSecret, CiError> {
    let path = private_path(temp);
    decode_private(&path, &read_private(&path)?)
}

pub(super) fn consume_private(temp: &Path) -> Result<StaticSecret, CiError> {
    let path = private_path(temp);
    let text = read_private(&path)?;
    fs::remove_file(&path)
        .map_err(|e| CiError::new(format!("cannot remove {}: {e}", path.display())))?;
    decode_private(&path, &text)
}

fn read_private(path: &Path) -> Result<Zeroizing<String>, CiError> {
    let meta = fs::symlink_metadata(path).map_err(|_| {
        CiError::new(format!(
            "no private key at {}: run `velnor-ci sources keygen` first in this job",
            path.display()
        ))
    })?;
    if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 {
        return Err(CiError::new(format!(
            "{} is not a private regular file",
            path.display()
        )));
    }
    fs::read_to_string(path)
        .map(Zeroizing::new)
        .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
}

fn decode_private(path: &Path, text: &str) -> Result<StaticSecret, CiError> {
    let bytes = Zeroizing::new(
        decode_hex::<32>(text)
            .ok_or_else(|| CiError::new(format!("{} does not hold a key", path.display())))?,
    );
    Ok(StaticSecret::from(*bytes))
}

fn create_private(temp: &Path) -> Result<StaticSecret, CiError> {
    let secret = random_secret()?;
    let directory = temp.join(KEY_DIRECTORY);
    let fail = |e: std::io::Error| CiError::new(format!("cannot store the private key: {e}"));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&directory)
        .map_err(fail)?;
    let partial = directory.join(super::unique(".partial"));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&partial)
        .and_then(|mut file| {
            let text = Zeroizing::new(hex(secret.as_bytes()));
            file.write_all(text.as_bytes())
        })
        .and_then(|()| fs::rename(&partial, private_path(temp)));
    if let Err(e) = written {
        drop(fs::remove_file(&partial));
        return Err(fail(e));
    }
    Ok(secret)
}
