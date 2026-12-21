// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ring::digest;
use rustix::fs::{FileType, Mode, OFlags, fstat};
use rustix::io::Errno;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

use super::inputs::MiseInputs;
use super::source::job_home;
use super::tools::Tools;
use crate::exec::{ExecError, JobCancel, StepContext};
use crate::expr::hex_digest;

pub(super) const BINARY: &str = "mise";

fn refused(binary: &Path, why: &str) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: {} {why}; the tools store holds only real files",
        binary.display()
    ))
}

pub(super) async fn sha256_hex(file: std::fs::File, binary: &Path) -> Result<String, ExecError> {
    let io = |source| ExecError::io(format!("read {}", binary.display()), source);
    let mut file = tokio::fs::File::from_std(file);
    let mut context = digest::Context::new(&digest::SHA256);
    let mut chunk = vec![0_u8; 1 << 16];
    loop {
        let read = file.read(&mut chunk).await.map_err(io)?;
        if read == 0 {
            break;
        }
        context.update(&chunk[..read]);
    }
    Ok(hex_digest(context.finish().as_ref()))
}

pub(super) async fn locate_binary(
    inputs: &MiseInputs,
    expected: &str,
    held: &Tools,
) -> Result<Option<PathBuf>, ExecError> {
    let binary = held.real.join(BINARY).join(&inputs.version).join(BINARY);
    let relative = Path::new(BINARY).join(&inputs.version).join(BINARY);
    let descriptor = match held.open_below(&relative, OFlags::RDONLY | OFlags::NONBLOCK) {
        Ok(descriptor) => descriptor,
        Err(Errno::NOENT) => return Ok(None),
        Err(Errno::LOOP) => return Err(refused(&binary, "is reached through a link")),
        Err(Errno::NOTDIR) => {
            return Err(refused(
                &binary,
                "is reached through a link or a non-directory",
            ));
        }
        Err(other) => {
            return Err(ExecError::io(
                format!("open {}", binary.display()),
                other.into(),
            ));
        }
    };
    let stats = fstat(&descriptor)
        .map_err(|error| ExecError::io(format!("stat {}", binary.display()), error.into()))?;
    if FileType::from_raw_mode(stats.st_mode) != FileType::RegularFile {
        return Err(refused(&binary, "is not a regular file"));
    }
    let actual = sha256_hex(descriptor.into(), &binary).await?;
    let job_digest_differs =
        !inputs.sha256.is_empty() && !actual.eq_ignore_ascii_case(&inputs.sha256);
    if job_digest_differs || !actual.eq_ignore_ascii_case(expected) {
        return Err(ExecError::Invalid(format!(
            "mise {} sha256 mismatch",
            inputs.version
        )));
    }
    Ok(Some(binary))
}

const RELEASES: &str = "https://github.com/jdx/mise/releases/download";
const BASE_URL_VARIABLE: &str = "VELNOR_TEST_MISE_BASE_URL";
const SHA256_VARIABLE: &str = "VELNOR_TEST_MISE_SHA256";
const MAX_BYTES: u64 = 268_435_456;
pub(super) const PARTIAL_PREFIX: &str = ".mise-download-";
const LOCK_POLL: Duration = Duration::from_millis(50);
const MAX_REDIRECTS: usize = 5;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(300);

#[cfg(feature = "test-support")]
fn test_override(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

#[cfg(not(feature = "test-support"))]
fn test_override(_name: &str) -> Option<String> {
    None
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct PinnedSource {
    pub(super) url: String,
    pub(super) sha256: &'static str,
}

pub(super) fn pinned_source(
    version: &str,
    os: &str,
    arch: &str,
) -> Result<PinnedSource, ExecError> {
    let (suffix, key) = match (os, arch) {
        ("linux", "aarch64") => ("linux-arm64", "Linux-ARM64"),
        ("linux", "x86_64") => ("linux-x64", "Linux-X64"),
        ("macos", "aarch64") => ("macos-arm64", "macOS-ARM64"),
        ("macos", "x86_64") => ("macos-x64", "macOS-X64"),
        _ => {
            return Err(ExecError::Invalid(format!(
                "mise policy: no pinned mise binary for {os}-{arch}"
            )));
        }
    };
    let row = velnor_model::mise_binary(version)
        .map_err(|error| ExecError::Invalid(format!("mise policy: {error}")))?;
    let sha256 = row.sha256_for(key).ok_or_else(|| {
        ExecError::Invalid(format!(
            "mise policy: mise {version} has no {key} digest; add it to MISE_BINARIES"
        ))
    })?;
    let base = test_override(BASE_URL_VARIABLE).unwrap_or_else(|| RELEASES.to_owned());
    Ok(PinnedSource {
        url: format!("{base}/v{version}/mise-v{version}-{suffix}"),
        sha256,
    })
}

pub(super) fn expected_digest(version: &str) -> Result<String, ExecError> {
    let pinned = pinned_source(version, std::env::consts::OS, std::env::consts::ARCH)?;
    Ok(test_override(SHA256_VARIABLE).unwrap_or_else(|| pinned.sha256.to_owned()))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fetched {
    Done,
    Cancelled,
}

struct Partial {
    directory: OwnedFd,
    name: String,
}

impl Drop for Partial {
    fn drop(&mut self) {
        nofollow::remove_file(&self.directory, &self.name);
    }
}

async fn matches_existing(directory: &OwnedFd, name: &str, expected: &str) -> bool {
    let Ok(file) = nofollow::open_file(directory, name) else {
        return false;
    };
    let executable = file
        .metadata()
        .is_ok_and(|stats| stats.is_file() && stats.permissions().mode() & 0o7777 == 0o755);
    if !executable {
        return false;
    }
    sha256_hex(file, Path::new(name))
        .await
        .is_ok_and(|actual| actual.eq_ignore_ascii_case(expected))
}

async fn download(
    version: &str,
    url: &str,
    expected: &str,
    allow_http: bool,
    directory: &OwnedFd,
    partial: &str,
    destination: &str,
) -> Result<(), ExecError> {
    let failed = |error: reqwest::Error| {
        ExecError::Invalid(format!("mise {version} download failed: {error}"))
    };
    let io = |action: &str, source| ExecError::io(format!("{action} {partial}"), source);
    let mut builder = reqwest::Client::builder().https_only(!allow_http);
    if allow_http {
        builder = builder.no_proxy();
    }
    let client = builder
        .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(TOTAL_TIMEOUT)
        .build()
        .map_err(failed)?;
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let created =
        nofollow::create_file(directory, partial).map_err(|errno| io("create", errno.into()))?;
    let _partial = Partial {
        directory: directory
            .try_clone()
            .map_err(|source| io("duplicate the directory for", source))?,
        name: partial.to_owned(),
    };
    let mut file = tokio::fs::File::from_std(created);
    let mut context = digest::Context::new(&digest::SHA256);
    let mut received: u64 = 0;
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        received += u64::try_from(chunk.len()).unwrap_or(u64::MAX);
        if received > MAX_BYTES {
            return Err(ExecError::Invalid(format!(
                "mise {version} download exceeds 256 MiB"
            )));
        }
        context.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|source| io("write", source))?;
    }
    file.flush().await.map_err(|source| io("write", source))?;
    let actual = hex_digest(context.finish().as_ref());
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(ExecError::Invalid(format!(
            "mise {version} sha256 mismatch"
        )));
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o755))
        .await
        .map_err(|source| io("chmod", source))?;
    let dir = directory
        .try_clone()
        .map_err(|source| io("duplicate the directory for", source))?;
    let std_file = file.into_std().await;
    let (from, to) = (partial.to_owned(), destination.to_owned());
    tokio::task::spawn_blocking(move || nofollow::replace_file(&dir, &from, &to, &std_file))
        .await
        .map_err(|error| ExecError::Invalid(format!("mise install file task: {error}")))??;
    Ok(())
}

async fn acquire(
    directory: &OwnedFd,
    parent: &Path,
    cancel: Option<&JobCancel>,
    contended: &mut (dyn FnMut(&Path) + Send),
) -> Result<bool, ExecError> {
    let waiting = async {
        let mut announced = false;
        loop {
            let locked = nofollow::try_lock(directory).map_err(|errno| {
                ExecError::io(format!("lock {}", parent.display()), errno.into())
            })?;
            if locked {
                return Ok(true);
            }
            if !announced {
                announced = true;
                contended(parent);
            }
            tokio::time::sleep(LOCK_POLL).await;
        }
    };
    match cancel {
        Some(cancel) => tokio::select! {
            biased;
            () = cancel.cancelled() => Ok(false),
            result = waiting => result,
        },
        None => waiting.await,
    }
}

pub(super) async fn fetch_verified(
    version: &str,
    verified: &Verified,
    allow_http: bool,
    home: &Path,
    destination: &Path,
    cancel: Option<&JobCancel>,
    contended: &mut (dyn FnMut(&Path) + Send),
) -> Result<Fetched, ExecError> {
    let (url, expected_sha256) = (verified.url.as_str(), verified.expected.as_str());
    let parent = destination.parent().ok_or_else(|| {
        ExecError::Invalid(format!("{} has no parent directory", destination.display()))
    })?;
    let name = destination
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| ExecError::Invalid(format!("{} has no file name", destination.display())))?;
    let directory =
        nofollow::create_below_unlinked(home, parent, Mode::from_raw_mode(0o755)).await?;
    if !acquire(&directory, parent, cancel, contended).await? {
        return Ok(Fetched::Cancelled);
    }
    nofollow::remove_prefixed(&directory, parent, PARTIAL_PREFIX)?;
    if matches_existing(&directory, name, expected_sha256).await {
        return Ok(Fetched::Done);
    }
    let partial = format!("{PARTIAL_PREFIX}{}", Uuid::new_v4());
    let transfer = download(
        version,
        url,
        expected_sha256,
        allow_http,
        &directory,
        &partial,
        name,
    );
    match cancel {
        Some(cancel) => tokio::select! {
            biased;
            () = cancel.cancelled() => Ok(Fetched::Cancelled),
            result = transfer => result.map(|()| Fetched::Done),
        },
        None => transfer.await.map(|()| Fetched::Done),
    }
}

pub(super) struct Verified {
    url: String,
    expected: String,
}

impl Verified {
    pub(super) fn digest(&self) -> String {
        self.expected.clone()
    }
}

pub(super) fn verify_inputs(inputs: &MiseInputs) -> Result<Verified, ExecError> {
    let pinned = pinned_source(
        &inputs.version,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )?;
    let expected = expected_digest(&inputs.version)?;
    if !inputs.sha256.is_empty() && !inputs.sha256.eq_ignore_ascii_case(&expected) {
        return Err(ExecError::Invalid(format!(
            "mise {} sha256 input does not match the pinned digest",
            inputs.version
        )));
    }
    Ok(Verified {
        url: pinned.url,
        expected,
    })
}

pub(super) async fn provision(
    ctx: &mut StepContext<'_>,
    inputs: &MiseInputs,
    verified: &Verified,
    binary: &Path,
) -> Result<Fetched, ExecError> {
    let home = job_home().await?;
    let allow_http = test_override(BASE_URL_VARIABLE).is_some();
    let cancel = ctx.cancel.clone();
    let mut announce = |directory: &Path| {
        ctx.log(&format!(
            "velnor: waiting for the mise download lock on {}",
            directory.display()
        ));
    };
    fetch_verified(
        &inputs.version,
        verified,
        allow_http,
        &home,
        binary,
        cancel.as_ref(),
        &mut announce,
    )
    .await
}

pub(super) mod nofollow;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transfer_tests;
