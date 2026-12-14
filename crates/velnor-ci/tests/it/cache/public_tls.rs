// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::thread;

use rcgen::{
    BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType,
};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

use super::public_git::{SHA, git};
use super::public_verdicts::{everything, public_sources};
use crate::io::Repo as Checkout;

const PUBLIC: &str = r#"{"full_name":"acme/shared-lib","private":false}"#;
const EMPTY_TREE: &str = r#"{"sha":"0","tree":[],"truncated":false}"#;

struct Pki {
    ca_pem: String,
    leaf_der: Vec<u8>,
    leaf_key: Vec<u8>,
}

fn pki() -> Pki {
    let fail = |e: rcgen::Error| -> ! { unreachable!("{e}") };
    let ca_key = KeyPair::generate().unwrap_or_else(|e| fail(e));
    let mut ca = CertificateParams::new(Vec::<String>::new()).unwrap_or_else(|e| fail(e));
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign];
    let ca_cert = ca.self_signed(&ca_key).unwrap_or_else(|e| fail(e));
    let mut leaf = CertificateParams::new(Vec::<String>::new()).unwrap_or_else(|e| fail(e));
    leaf.subject_alt_names = vec![SanType::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST))];
    leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    let leaf_key = KeyPair::generate().unwrap_or_else(|e| fail(e));
    let leaf_cert = leaf
        .signed_by(&leaf_key, &Issuer::from_params(&ca, &ca_key))
        .unwrap_or_else(|e| fail(e));
    Pki {
        ca_pem: ca_cert.pem(),
        leaf_der: leaf_cert.der().to_vec(),
        leaf_key: leaf_key.serialize_der(),
    }
}

fn serve_public_over_tls(pki: &Pki) -> String {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(pki.leaf_key.clone()));
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(|builder| {
            builder
                .with_no_client_auth()
                .with_single_cert(vec![pki.leaf_der.clone().into()], key)
        })
        .unwrap_or_else(|e| unreachable!("{e}"));
    let config = Arc::new(config);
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
            let body = if String::from_utf8_lossy(&request[..read]).contains("/git/trees/") {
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
    let pki = pki();
    let url = serve_public_over_tls(&pki);
    let bundle = Checkout::new("public-tls-ca");
    bundle.write_unstaged("ca.pem", &pki.ca_pem);
    let ca = bundle.root().join("ca.pem");
    let ca = ca.to_string_lossy();
    let sources = [("dep", git("acme/shared-lib", SHA))];
    let (output, written) = public_sources(&sources, &url, &[("SSL_CERT_FILE", &ca)]);
    let text = everything(&output);
    assert!(output.status.success(), "{text}");
    assert_eq!(written, "verdicts={\"acme/shared-lib\":false}\n", "{text}");
    assert!(text.contains("UnknownIssuer"), "{text}");
}
