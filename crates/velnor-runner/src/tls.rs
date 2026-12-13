// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, anyhow, bail};
use rustls::ClientConfig;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::{self, PemObject};
#[cfg(target_os = "linux")]
use rustls::{RootCertStore, client::WebPkiServerVerifier};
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
        roots
            .add(certificate)
            .with_context(|| format!("add a root from {SSL_CERT_FILE}"))?;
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
    let roots = read_pem_roots(Path::new(&path))
        .map_err(|error| anyhow!("{SSL_CERT_FILE} names {}: {error}", path.to_string_lossy()))?;
    if roots.is_empty() {
        bail!(
            "{SSL_CERT_FILE} names {}, which holds no certificate",
            path.to_string_lossy()
        );
    }
    Ok(roots)
}

#[cfg(target_os = "linux")]
fn read_pem_roots(path: &Path) -> Result<Vec<CertificateDer<'static>>, pem::Error> {
    CertificateDer::pem_file_iter(path).and_then(Iterator::collect::<Result<Vec<_>, _>>)
}

#[cfg(not(target_os = "linux"))]
fn read_pem_roots(path: &Path) -> Result<Vec<CertificateDer<'static>>, pem::Error> {
    let mut roots = Vec::new();
    for item in CertificateDer::pem_file_iter(path)? {
        match item {
            Ok(certificate) => match platform_accepts(&certificate) {
                Ok(()) => roots.push(certificate),
                Err(reason) => eprintln!(
                    "warning: loading a CA certificate: {}: skipped a certificate: {reason}",
                    path.display()
                ),
            },
            Err(error) => eprintln!(
                "warning: loading a CA certificate: {}: skipped a block: {error}",
                path.display()
            ),
        }
    }
    Ok(roots)
}

#[cfg(target_os = "macos")]
fn platform_accepts(certificate: &CertificateDer<'_>) -> Result<(), String> {
    security_framework::certificate::SecCertificate::from_der(certificate)
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(all(not(target_os = "linux"), not(target_os = "macos")))]
fn platform_accepts(_: &CertificateDer<'_>) -> Result<(), String> {
    Ok(())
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
                Ok(certificates) => roots.extend(certificates),
                Err(error) => eprintln!(
                    "warning: loading a CA certificate: {}: {error}",
                    path.display()
                ),
            }
        }
    }
    roots
}
