// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use x25519_dalek::StaticSecret;

use crate::cli::SourcesKeygenArgs;
use crate::error::CiError;
use crate::handoff::{PUBLIC_KEY_FILE, decode_hex};
use crate::handoff_crypto::{public_of, random_secret};
use crate::io::release_assets::hex;

const KEY_DIRECTORY: &str = "velnor-sources-key";
const PRIVATE_FILE: &str = "private.key";

fn private_path(temp: &Path) -> PathBuf {
    temp.join(KEY_DIRECTORY).join(PRIVATE_FILE)
}

pub(super) fn run(args: &SourcesKeygenArgs) -> Result<String, CiError> {
    let temp = super::runner_temp()?;
    let secret = match load_private(&temp) {
        Ok(secret) => secret,
        Err(_) => create_private(&temp)?,
    };
    fs::create_dir_all(&args.into)
        .map_err(|e| CiError::new(format!("cannot create {}: {e}", args.into.display())))?;
    let line = format!("{}\n", hex(&public_of(&secret)));
    super::write_atomically(&args.into.join(PUBLIC_KEY_FILE), line.as_bytes())?;
    Ok(format!(
        "Wrote the public key to {}\n",
        args.into.join(PUBLIC_KEY_FILE).display()
    ))
}

pub(super) fn load_private(temp: &Path) -> Result<StaticSecret, CiError> {
    let path = private_path(temp);
    let meta = fs::symlink_metadata(&path).map_err(|_| {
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
    let text = fs::read_to_string(&path)
        .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))?;
    decode_hex::<32>(&text)
        .map(StaticSecret::from)
        .ok_or_else(|| CiError::new(format!("{} does not hold a key", path.display())))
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
        .and_then(|mut file| file.write_all(hex(secret.as_bytes()).as_bytes()))
        .and_then(|()| fs::rename(&partial, private_path(temp)));
    if let Err(e) = written {
        drop(fs::remove_file(&partial));
        return Err(fail(e));
    }
    Ok(secret)
}
