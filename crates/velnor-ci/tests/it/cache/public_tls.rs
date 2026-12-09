// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::public_git::{SHA, git};
use super::public_verdicts::{everything, public_sources};

const CA_BUNDLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/data/tls/ca.pem");
const LEAF_CERTIFICATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/data/tls/leaf.pem");
const LEAF_KEY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/it/data/tls/TEST-ONLY-not-a-secret-leaf-key.pem"
);
const PUBLIC: &str = r#"{"full_name":"acme/shared-lib","private":false}"#;
const EMPTY_TREE: &str = r#"{"sha":"0","tree":[],"truncated":false}"#;

fn server_config() -> Arc<rustls::ServerConfig> {
    let mut chain = Vec::new();
    for item in ureq::tls::parse_pem(&fs::read(LEAF_CERTIFICATE).unwrap_or_default()) {
        if let Ok(ureq::tls::PemItem::Certificate(certificate)) = item {
            chain.push(CertificateDer::from(certificate.der().to_vec()));
        }
    }
    let key_pem = fs::read(LEAF_KEY).unwrap_or_default();
    let Some(Ok(ureq::tls::PemItem::PrivateKey(key))) = ureq::tls::parse_pem(&key_pem).next()
    else {
        unreachable!("the leaf key fixture holds no private key");
    };
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.der().to_vec()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|builder| builder.with_no_client_auth().with_single_cert(chain, key));
    Arc::new(config.unwrap_or_else(|e| unreachable!("{e}")))
}

/// Answers every lookup as a public repository with an empty file tree, over TLS with a leaf
/// that only the CA of `ca.pem` signs.
fn serve_public_over_tls() -> String {
    let config = server_config();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let url = format!(
        "https://{}",
        listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"))
    );
    thread::spawn(move || {
        for tcp in listener.incoming().flatten() {
            let Ok(connection) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                continue;
            };
            let mut stream = rustls::StreamOwned::new(connection, tcp);
            let mut request = [0_u8; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            let first_line = String::from_utf8_lossy(&request[..read]);
            let body = if first_line.contains("/git/trees/") {
                EMPTY_TREE
            } else {
                PUBLIC
            };
            drop(write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            ));
            stream.conn.send_close_notify();
            drop(stream.flush());
        }
    });
    url
}

#[test]
fn a_ca_named_by_the_job_cannot_make_a_dependency_look_public() {
    let url = serve_public_over_tls();
    let sources = [("dep", git("acme/shared-lib", SHA))];
    let (output, written) = public_sources(&sources, &url, &[("SSL_CERT_FILE", CA_BUNDLE)]);
    let text = everything(&output);
    assert!(output.status.success(), "{text}");
    assert_eq!(written, "verdicts={\"acme/shared-lib\":false}\n", "{text}");
    assert!(text.contains("UnknownIssuer"), "{text}");
}
