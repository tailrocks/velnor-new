// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, anyhow, bail};
use rustls::ClientConfig;
#[cfg(not(target_os = "macos"))]
use rustls::RootCertStore;
#[cfg(target_os = "linux")]
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{self, PemObject};
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

const SSL_CERT_FILE: &str = "SSL_CERT_FILE";
const SSL_CERT_DIR: &str = "SSL_CERT_DIR";
#[cfg(target_os = "linux")]
const SYSTEM_CERT_FILES: [&str; 8] = [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/pki/tls/cacert.pem",
    "/etc/ssl/cert.pem",
    "/opt/etc/ssl/certs/ca-certificates.crt",
    "/etc/ssl/certs/cacert.pem",
];
#[cfg(target_os = "linux")]
const SYSTEM_CERT_FILE_OVERRIDE: &str = "VELNOR_SYSTEM_CERT_FILE";

pub(crate) fn client_config() -> Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| build().map_err(|error| format!("{error:#}")))
        .clone()
        .map_err(|message| anyhow!(message))
}

fn build() -> Result<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = verifier(extra_roots()?, &provider)?;
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .context("select TLS protocol versions")?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

#[cfg(not(target_os = "linux"))]
fn verifier(
    extra: Vec<CertificateDer<'static>>,
    provider: &Arc<CryptoProvider>,
) -> Result<Arc<dyn ServerCertVerifier>> {
    let mut roots = extra;
    roots.extend(ssl_cert_dir_roots());
    let verifier =
        rustls_platform_verifier::Verifier::new_with_extra_roots(roots, Arc::clone(provider))
            .context("build the platform certificate verifier")?;
    Ok(Arc::new(verifier))
}

#[cfg(target_os = "linux")]
fn verifier(
    extra: Vec<CertificateDer<'static>>,
    provider: &Arc<CryptoProvider>,
) -> Result<Arc<dyn ServerCertVerifier>> {
    let mut roots = RootCertStore::empty();
    for certificate in extra {
        if let Err(error) = roots.add(certificate) {
            let path = std::env::var_os(SSL_CERT_FILE).unwrap_or_else(|| SSL_CERT_FILE.into());
            eprintln!(
                "warning: loading a CA certificate: {}: skipped a certificate: {error}",
                Path::new(&path).display()
            );
        }
    }
    let mut directories = Vec::new();
    if let Some(value) = std::env::var_os(SSL_CERT_DIR) {
        directories
            .extend(std::env::split_paths(&value).filter(|path| !path.as_os_str().is_empty()));
    }
    directories.extend(openssl_probe::candidate_cert_dirs().map(PathBuf::from));
    for directory in &directories {
        add_loaded(
            &mut roots,
            rustls_native_certs::load_certs_from_paths(None, Some(directory)),
        );
    }
    if let Some(file) = system_cert_file() {
        add_loaded(
            &mut roots,
            rustls_native_certs::load_certs_from_paths(Some(&file), None),
        );
    }
    if roots.is_empty() {
        bail!("no CA certificate was loaded from the system or from {SSL_CERT_FILE}");
    }
    let verifier =
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), Arc::clone(provider))
            .build()
            .context("build the certificate verifier")?;
    Ok(verifier)
}

#[cfg(target_os = "linux")]
fn system_cert_file() -> Option<PathBuf> {
    let overridden = if cfg!(feature = "test-support") {
        std::env::var_os(SYSTEM_CERT_FILE_OVERRIDE).map(PathBuf::from)
    } else {
        None
    };
    overridden.or_else(|| {
        SYSTEM_CERT_FILES
            .iter()
            .copied()
            .map(PathBuf::from)
            .find(|path| path.exists())
    })
}

#[cfg(target_os = "linux")]
fn add_loaded(roots: &mut RootCertStore, loaded: rustls_native_certs::CertificateResult) {
    for error in &loaded.errors {
        eprintln!("warning: loading a CA certificate: {error}");
    }
    roots.add_parsable_certificates(loaded.certs);
}

fn extra_roots() -> Result<Vec<CertificateDer<'static>>> {
    let Some(path) = std::env::var_os(SSL_CERT_FILE).filter(|path| !path.is_empty()) else {
        return Ok(Vec::new());
    };
    let loaded = read_pem_roots(Path::new(&path))
        .map_err(|error| anyhow!("{SSL_CERT_FILE} names {}: {error}", path.to_string_lossy()))?;
    if loaded.certificates.is_empty() {
        if loaded.rejected {
            bail!(
                "{SSL_CERT_FILE} names {}, whose roots were rejected",
                path.to_string_lossy()
            );
        }
        bail!(
            "{SSL_CERT_FILE} names {}, which holds no certificate",
            path.to_string_lossy()
        );
    }
    Ok(loaded.certificates)
}

struct PemRoots {
    certificates: Vec<CertificateDer<'static>>,
    rejected: bool,
}

fn read_pem_roots(path: &Path) -> Result<PemRoots, pem::Error> {
    let bytes = std::fs::read(path).map_err(pem::Error::Io)?;
    Ok(certificates_in(path, &bytes))
}

fn certificates_in(path: &Path, bytes: &[u8]) -> PemRoots {
    let spans = line_spans(bytes);
    let mut loaded = PemRoots {
        certificates: Vec::new(),
        rejected: false,
    };
    let mut index = 0;
    while index < spans.len() {
        let (start, end) = spans[index];
        let Some(label) = begin_label(&bytes[start..end]) else {
            index += 1;
            continue;
        };
        let certificate = label == b"CERTIFICATE";
        if let Some(end_index) = closing_line(&spans[index + 1..], bytes, label) {
            let segment_end = spans[index + 1 + end_index].1;
            if certificate {
                take_certificate(path, &mut loaded, &bytes[start..segment_end]);
            }
            index += end_index + 2;
            continue;
        }
        if certificate {
            loaded.rejected = true;
            eprintln!(
                "warning: loading a CA certificate: {}: skipped a block: missing section end",
                path.display()
            );
        }
        index = next_begin(&spans, bytes, index + 1).unwrap_or(spans.len());
    }
    loaded
}

fn line_spans(bytes: &[u8]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let start = index;
        while index < bytes.len() && bytes[index] != b'\n' && bytes[index] != b'\r' {
            index += 1;
        }
        spans.push((start, index));
        if index < bytes.len() && bytes[index] == b'\r' {
            index += 1;
        }
        if index < bytes.len() && bytes[index] == b'\n' {
            index += 1;
        }
    }
    spans
}

fn begin_label(line: &[u8]) -> Option<&[u8]> {
    let line = line.strip_prefix(b"-----BEGIN ")?;
    let mut trailer = 0;
    let mut pos = line.len();
    for (index, &byte) in line.iter().enumerate().rev() {
        if byte == b'-' {
            trailer += 1;
            pos = index;
        } else if !matches!(byte, b'\n' | b'\r' | b' ') {
            break;
        }
    }
    (trailer == 5).then_some(&line[..pos])
}

fn closing_line(spans: &[(usize, usize)], bytes: &[u8], label: &[u8]) -> Option<usize> {
    for (offset, &(start, end)) in spans.iter().enumerate() {
        let line = &bytes[start..end];
        if line.starts_with(b"-----BEGIN ") {
            return None;
        }
        if is_end_line(line, label) {
            return Some(offset);
        }
    }
    None
}

fn is_end_line(line: &[u8], label: &[u8]) -> bool {
    line.strip_prefix(b"-----END ")
        .and_then(|rest| rest.strip_prefix(label))
        .is_some_and(|rest| rest.starts_with(b"-----"))
}

fn next_begin(spans: &[(usize, usize)], bytes: &[u8], from: usize) -> Option<usize> {
    (from..spans.len()).find(|&index| {
        let (start, end) = spans[index];
        bytes[start..end].starts_with(b"-----BEGIN ")
    })
}

fn take_certificate(path: &Path, loaded: &mut PemRoots, segment: &[u8]) {
    let certificate = match CertificateDer::from_pem_slice(segment) {
        Ok(certificate) => certificate,
        Err(error) => {
            loaded.rejected = true;
            eprintln!(
                "warning: loading a CA certificate: {}: skipped a block: {error}",
                path.display()
            );
            return;
        }
    };
    match platform_accepts(&certificate) {
        Ok(()) => loaded.certificates.push(certificate),
        Err(reason) => {
            loaded.rejected = true;
            eprintln!(
                "warning: loading a CA certificate: {}: skipped a certificate: {reason}",
                path.display()
            );
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_accepts(certificate: &CertificateDer<'_>) -> Result<(), String> {
    security_framework::certificate::SecCertificate::from_der(certificate)
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(not(target_os = "macos"))]
fn platform_accepts(certificate: &CertificateDer<'_>) -> Result<(), String> {
    RootCertStore::empty()
        .add(certificate.clone())
        .map_err(|error| error.to_string())
}

#[cfg(not(target_os = "linux"))]
fn ssl_cert_dir_roots() -> Vec<CertificateDer<'static>> {
    let Some(value) = std::env::var_os(SSL_CERT_DIR) else {
        return Vec::new();
    };
    let mut roots = Vec::new();
    for directory in std::env::split_paths(&value).filter(|path| !path.as_os_str().is_empty()) {
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                eprintln!(
                    "warning: loading a CA certificate: {SSL_CERT_DIR} directory {}: {error}",
                    directory.display()
                );
                continue;
            }
        };
        for entry in entries {
            let path = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    eprintln!(
                        "warning: loading a CA certificate: {SSL_CERT_DIR} directory {}: {error}",
                        directory.display()
                    );
                    continue;
                }
            };
            if !path.is_file() {
                continue;
            }
            match read_pem_roots(&path) {
                Ok(loaded) => roots.extend(loaded.certificates),
                Err(error) => eprintln!(
                    "warning: loading a CA certificate: {}: {error}",
                    path.display()
                ),
            }
        }
    }
    roots
}
