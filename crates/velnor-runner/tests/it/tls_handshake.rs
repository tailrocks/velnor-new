// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, bail};
use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};
use reqwest::Method;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use time::OffsetDateTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::accept_async;
use uuid::Uuid;
use velnor_runner::protocol::{FeedStreamClient, github_json_http_response};

use super::support::TOKEN;

const CHILD: &str = "VELNOR_TLS_CHILD";
const HTTPS_PORT: &str = "VELNOR_TLS_HTTPS_PORT";
const WSS_PORT: &str = "VELNOR_TLS_WSS_PORT";
const CLEARED_VARIABLES: [&str; 11] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "VELNOR_SYSTEM_CERT_FILE",
];
#[cfg(target_os = "linux")]
const SYSTEM_BUNDLE: &str = "VELNOR_SYSTEM_CERT_FILE";
#[cfg(target_os = "linux")]
const UNIONED: &str = "a_root_in_ssl_cert_dir_and_a_root_in_ssl_cert_file_are_both_trusted";
#[cfg(target_os = "linux")]
const EMPTY: &str = "an_empty_ssl_cert_file_leaves_the_roots_in_ssl_cert_dir_trusted";
#[cfg(any(target_os = "linux", target_os = "macos"))]
const SECOND: &str = "a_root_in_the_second_directory_of_ssl_cert_dir_is_trusted";
#[cfg(target_os = "linux")]
const SYSTEM_AND_FILE: &str = "a_system_bundle_and_ssl_cert_file_are_both_trusted";
const TRUSTED: &str = "https_and_wss_both_complete_a_handshake_with_a_root_from_ssl_cert_file";
const REFUSED: &str = "https_and_wss_both_refuse_a_certificate_from_an_unknown_ca";

struct Pki {
    ca_pem: String,
    leaf_der: Vec<u8>,
    leaf_key: Vec<u8>,
}

fn pki() -> Result<Pki> {
    let now = OffsetDateTime::now_utc();
    let ca_key = KeyPair::generate()?;
    let mut ca = CertificateParams::new(Vec::<String>::new())?;
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.distinguished_name
        .push(DnType::CommonName, "velnor tls test ca");
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    ca.not_before = now - time::Duration::days(1);
    ca.not_after = now + time::Duration::days(30);
    let ca_cert = ca.self_signed(&ca_key)?;
    let mut leaf = CertificateParams::new(vec!["localhost".to_owned()])?;
    leaf.distinguished_name
        .push(DnType::CommonName, "localhost");
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    leaf.not_before = now - time::Duration::days(1);
    leaf.not_after = now + time::Duration::days(30);
    let leaf_key = KeyPair::generate()?;
    let leaf_cert = leaf.signed_by(&leaf_key, &Issuer::from_params(&ca, &ca_key))?;
    Ok(Pki {
        ca_pem: ca_cert.pem(),
        leaf_der: leaf_cert.der().to_vec(),
        leaf_key: leaf_key.serialize_der(),
    })
}

fn acceptor(pki: &Pki) -> Result<TlsAcceptor> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![pki.leaf_der.clone().into()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pki.leaf_key.clone())),
        )?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

#[derive(Default)]
struct Served {
    https_requests: AtomicUsize,
    wss_upgrades: AtomicUsize,
    https_refusals: Mutex<Vec<String>>,
    wss_refusals: Mutex<Vec<String>>,
}

fn record(refusals: &Mutex<Vec<String>>, error: &std::io::Error) {
    if let Ok(mut refusals) = refusals.lock() {
        refusals.push(error.to_string());
    }
}

async fn wait_for_refusals(served: &Served) -> (Vec<String>, Vec<String>) {
    let read = |refusals: &Mutex<Vec<String>>| refusals.lock().map_or_default(|list| list.clone());
    for _ in 0..100 {
        let (https, wss) = (read(&served.https_refusals), read(&served.wss_refusals));
        if !https.is_empty() && !wss.is_empty() {
            return (https, wss);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    (read(&served.https_refusals), read(&served.wss_refusals))
}

async fn serve_https(listener: TcpListener, acceptor: TlsAcceptor, served: Arc<Served>) {
    while let Ok((stream, _)) = listener.accept().await {
        let (acceptor, served) = (acceptor.clone(), Arc::clone(&served));
        tokio::spawn(async move {
            let mut tls = match acceptor.accept(stream).await {
                Ok(tls) => tls,
                Err(error) => return record(&served.https_refusals, &error),
            };
            let mut seen = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !seen.windows(4).any(|window| window == b"\r\n\r\n") {
                match tls.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(read) => seen.extend_from_slice(&chunk[..read]),
                }
            }
            served.https_requests.fetch_add(1, Ordering::SeqCst);
            let reply = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}";
            let _ = tls.write_all(reply.as_bytes()).await;
            let _ = tls.shutdown().await;
        });
    }
}

async fn serve_wss(listener: TcpListener, acceptor: TlsAcceptor, served: Arc<Served>) {
    while let Ok((stream, _)) = listener.accept().await {
        let (acceptor, served) = (acceptor.clone(), Arc::clone(&served));
        tokio::spawn(async move {
            let tls = match acceptor.accept(stream).await {
                Ok(tls) => tls,
                Err(error) => return record(&served.wss_refusals, &error),
            };
            if accept_async(tls).await.is_ok() {
                served.wss_upgrades.fetch_add(1, Ordering::SeqCst);
            }
        });
    }
}

async fn client_report() -> Result<()> {
    let https_port = std::env::var(HTTPS_PORT)?;
    let wss_port = std::env::var(WSS_PORT)?;
    let https = github_json_http_response(
        Method::GET,
        &format!("https://localhost:{https_port}/"),
        TOKEN,
        None,
        Duration::from_secs(20),
    )
    .await
    .map(|_| ());
    let wss = FeedStreamClient::new(&format!("wss://localhost:{wss_port}/_apis/feed"), TOKEN)?
        .connect()
        .await
        .map(|_| ());
    for (name, outcome) in [("https", https), ("wss", wss)] {
        match outcome {
            Ok(()) => println!("{name}=ok"),
            Err(error) => println!("{name}=err {}", format!("{error:?}").replace('\n', " ")),
        }
    }
    Ok(())
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self> {
        let path =
            std::env::temp_dir().join(format!("tls{}", &Uuid::new_v4().simple().to_string()[..12]));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn run_scenario(
    name: &str,
    pki: &Pki,
    env: &[(&str, &std::ffi::OsStr)],
) -> Result<(String, Arc<Served>)> {
    let acceptor = acceptor(pki)?;
    let https = TcpListener::bind("127.0.0.1:0").await?;
    let wss = TcpListener::bind("127.0.0.1:0").await?;
    let (https_port, wss_port) = (https.local_addr()?.port(), wss.local_addr()?.port());
    let served = Arc::new(Served::default());
    let servers = [
        tokio::spawn(serve_https(https, acceptor.clone(), Arc::clone(&served))),
        tokio::spawn(serve_wss(wss, acceptor, Arc::clone(&served))),
    ];
    let mut command = client_command(name)?;
    command
        .env(HTTPS_PORT, https_port.to_string())
        .env(WSS_PORT, wss_port.to_string());
    for (name, value) in env {
        command.env(name, value);
    }
    let report = run_client(command).await;
    for server in servers {
        server.abort();
    }
    Ok((report?, served))
}

fn write_pem(directory: &Path, name: &str, pem: &str) -> Result<PathBuf> {
    let path = directory.join(name);
    std::fs::write(&path, pem)?;
    Ok(path)
}

fn client_command(name: &str) -> Result<tokio::process::Command> {
    let mut command = tokio::process::Command::new(std::env::current_exe()?);
    command
        .args(["--exact", &format!("tls_handshake::{name}"), "--nocapture"])
        .env(CHILD, "1");
    for variable in CLEARED_VARIABLES {
        command.env_remove(variable);
    }
    Ok(command)
}

async fn run_client(mut command: tokio::process::Command) -> Result<String> {
    let output = command.output().await.context("run the TLS client")?;
    let report = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.status.success() {
        bail!(
            "the TLS client failed: {report}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(report)
}

#[tokio::test]
async fn https_and_wss_both_complete_a_handshake_with_a_root_from_ssl_cert_file() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, scratch) = (pki()?, Scratch::new()?);
    let ca = write_pem(scratch.path(), "ca.pem", &pki.ca_pem)?;
    let (report, served) =
        run_scenario(TRUSTED, &pki, &[("SSL_CERT_FILE", ca.as_os_str())]).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn https_and_wss_both_refuse_a_certificate_from_an_unknown_ca() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (report, served) = run_scenario(REFUSED, &pki()?, &[]).await?;
    assert!(report.contains("https=err"), "{report}");
    assert!(report.contains("wss=err"), "{report}");
    let (https, wss) = wait_for_refusals(&served).await;
    assert!(
        https.iter().any(|error| error.contains("UnknownCA")),
        "{https:?}"
    );
    assert!(
        wss.iter().any(|error| error.contains("UnknownCA")),
        "{wss:?}"
    );
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 0);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 0);
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_root_in_ssl_cert_dir_and_a_root_in_ssl_cert_file_are_both_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (from_dir, from_file) = (pki()?, pki()?);
    let (dir, file) = (Scratch::new()?, Scratch::new()?);
    write_pem(dir.path(), "a.pem", &from_dir.ca_pem)?;
    let file = write_pem(file.path(), "b.pem", &from_file.ca_pem)?;
    let env = [
        ("SSL_CERT_DIR", dir.path().as_os_str()),
        ("SSL_CERT_FILE", file.as_os_str()),
    ];
    for pki in [&from_dir, &from_file] {
        let (report, _) = run_scenario(UNIONED, pki, &env).await?;
        assert!(report.contains("https=ok"), "{report}");
        assert!(report.contains("wss=ok"), "{report}");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_empty_ssl_cert_file_leaves_the_roots_in_ssl_cert_dir_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, dir) = (pki()?, Scratch::new()?);
    write_pem(dir.path(), "a.pem", &pki.ca_pem)?;
    let env = [
        ("SSL_CERT_DIR", dir.path().as_os_str()),
        ("SSL_CERT_FILE", std::ffi::OsStr::new("")),
    ];
    let (report, _) = run_scenario(EMPTY, &pki, &env).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_root_in_the_second_directory_of_ssl_cert_dir_is_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, first, second) = (pki()?, Scratch::new()?, Scratch::new()?);
    write_pem(second.path(), "a.pem", &pki.ca_pem)?;
    let dirs = std::env::join_paths([first.path(), second.path()])?;
    let (report, served) =
        run_scenario(SECOND, &pki, &[("SSL_CERT_DIR", dirs.as_os_str())]).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_system_bundle_and_ssl_cert_file_are_both_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (system, configured) = (pki()?, pki()?);
    let (system_dir, configured_dir) = (Scratch::new()?, Scratch::new()?);
    let system_bundle = write_pem(system_dir.path(), "system.pem", &system.ca_pem)?;
    let configured_file = write_pem(configured_dir.path(), "configured.pem", &configured.ca_pem)?;
    let env = [
        (SYSTEM_BUNDLE, system_bundle.as_os_str()),
        ("SSL_CERT_FILE", configured_file.as_os_str()),
    ];
    for pki in [&system, &configured] {
        let (report, served) = run_scenario(SYSTEM_AND_FILE, pki, &env).await?;
        assert!(report.contains("https=ok"), "{report}");
        assert!(report.contains("wss=ok"), "{report}");
        assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
        assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_root_in_the_second_directory_of_ssl_cert_dir_is_trusted() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (pki, first, second) = (pki()?, Scratch::new()?, Scratch::new()?);
    write_pem(second.path(), "a.pem", &pki.ca_pem)?;
    std::fs::create_dir(second.path().join("nested"))?;
    std::os::unix::fs::symlink(
        second.path().join("missing.pem"),
        second.path().join("dangling.pem"),
    )?;
    std::fs::remove_dir(first.path())?;
    let dirs = std::env::join_paths([first.path(), second.path()])?;
    let (report, served) =
        run_scenario(SECOND, &pki, &[("SSL_CERT_DIR", dirs.as_os_str())]).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    assert_eq!(served.wss_upgrades.load(Ordering::SeqCst), 1);
    Ok(())
}
