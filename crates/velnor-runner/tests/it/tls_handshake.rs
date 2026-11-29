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
const PUBLIC_URL: &str = "VELNOR_TLS_PUBLIC_URL";
const PUBLIC_SERVER: &str = "https://api.github.com/";
const CLEARED_VARIABLES: [&str; 10] = [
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
];
const KEPT: &str = "a_public_ca_server_still_verifies_when_ssl_cert_file_names_a_custom_ca";
const EMPTY: &str = "an_empty_ssl_cert_file_is_treated_as_unset";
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

async fn public_report(url: &str) -> Result<()> {
    let outcome = github_json_http_response(Method::GET, url, TOKEN, None, Duration::from_secs(20))
        .await
        .map(|_| ());
    match outcome {
        Ok(()) => println!("https=ok"),
        Err(error) => println!("https=err {}", format!("{error:?}").replace('\n', " ")),
    }
    Ok(())
}

async fn client_report() -> Result<()> {
    if let Ok(url) = std::env::var(PUBLIC_URL) {
        return public_report(&url).await;
    }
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

async fn run_scenario(name: &str, trust_the_ca: bool) -> Result<(String, Arc<Served>)> {
    let pki = pki()?;
    let acceptor = acceptor(&pki)?;
    let https = TcpListener::bind("127.0.0.1:0").await?;
    let wss = TcpListener::bind("127.0.0.1:0").await?;
    let (https_port, wss_port) = (https.local_addr()?.port(), wss.local_addr()?.port());
    let served = Arc::new(Served::default());
    let servers = [
        tokio::spawn(serve_https(https, acceptor.clone(), Arc::clone(&served))),
        tokio::spawn(serve_wss(wss, acceptor, Arc::clone(&served))),
    ];
    let scratch = Scratch::new()?;
    let ca = scratch.path().join("ca.pem");
    std::fs::write(&ca, &pki.ca_pem)?;
    let mut command = client_command(name)?;
    command
        .env(HTTPS_PORT, https_port.to_string())
        .env(WSS_PORT, wss_port.to_string());
    if trust_the_ca {
        command.env("SSL_CERT_FILE", &ca);
    }
    let report = run_client(command).await;
    for server in servers {
        server.abort();
    }
    Ok((report?, served))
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

async fn run_public(name: &str, ssl_cert_file: &std::ffi::OsStr) -> Result<String> {
    let mut command = client_command(name)?;
    command
        .env(PUBLIC_URL, PUBLIC_SERVER)
        .env("SSL_CERT_FILE", ssl_cert_file);
    run_client(command).await
}

#[tokio::test]
async fn https_and_wss_both_complete_a_handshake_with_a_root_from_ssl_cert_file() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (report, served) = run_scenario(TRUSTED, true).await?;
    assert!(report.contains("https=ok"), "{report}");
    assert!(report.contains("wss=ok"), "{report}");
    assert_eq!(served.https_requests.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn https_and_wss_both_refuse_a_certificate_from_an_unknown_ca() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let (report, served) = run_scenario(REFUSED, false).await?;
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

#[tokio::test]
async fn a_public_ca_server_still_verifies_when_ssl_cert_file_names_a_custom_ca() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let scratch = Scratch::new()?;
    let ca = scratch.path().join("ca.pem");
    std::fs::write(&ca, pki()?.ca_pem)?;
    let report = run_public(KEPT, ca.as_os_str()).await?;
    assert!(report.contains("https=ok"), "{report}");
    Ok(())
}

#[tokio::test]
async fn an_empty_ssl_cert_file_is_treated_as_unset() -> Result<()> {
    if std::env::var_os(CHILD).is_some() {
        return client_report().await;
    }
    let report = run_public(EMPTY, std::ffi::OsStr::new("")).await?;
    assert!(report.contains("https=ok"), "{report}");
    Ok(())
}
