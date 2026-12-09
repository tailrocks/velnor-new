// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use super::public_git::{SHA, git};
use super::public_verdicts::{everything, public_sources};
use crate::io::Repo as Checkout;

const PUBLIC: &str = r#"{"full_name":"acme/shared-lib","private":false}"#;

fn openssl(directory: &Path, args: &[&str]) {
    let output = Command::new("openssl")
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap_or_else(|e| unreachable!("the openssl command is required: {e}"));
    assert!(output.status.success(), "{args:?}: {output:?}");
}

/// Serves the repository reply over TLS with a leaf signed by a throwaway CA (`ca.pem`). A file server
/// cannot also serve the file tree below it, so a trusted handshake ends at the tree lookup: the
/// test pins the handshake failure itself.
struct TlsServer {
    child: Child,
    url: String,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self.child.kill().ok();
        self.child.wait().ok();
    }
}

fn tls_server(directory: &Path) -> TlsServer {
    let ext = "subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n";
    fs::write(directory.join("leaf.ext"), ext).unwrap_or_else(|e| unreachable!("{e}"));
    let ec = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1"];
    openssl(
        directory,
        &[
            &[
                "req",
                "-x509",
                "-nodes",
                "-days",
                "1",
                "-subj",
                "/CN=Evil Job CA",
            ][..],
            &ec,
            &["-keyout", "ca.key", "-out", "ca.pem"],
            &["-addext", "basicConstraints=critical,CA:TRUE"],
            &["-addext", "keyUsage=critical,keyCertSign"],
        ]
        .concat(),
    );
    openssl(
        directory,
        &[
            &["req", "-new", "-nodes", "-subj", "/CN=localhost"][..],
            &ec,
            &["-keyout", "leaf.key", "-out", "leaf.csr"],
        ]
        .concat(),
    );
    openssl(
        directory,
        &[
            "x509",
            "-req",
            "-in",
            "leaf.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-days",
            "1",
            "-extfile",
            "leaf.ext",
            "-out",
            "leaf.pem",
            "-CAcreateserial",
        ],
    );
    let route = directory.join("www/repos/acme");
    fs::create_dir_all(&route).unwrap_or_else(|e| unreachable!("{e}"));
    let reply = format!(
        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{PUBLIC}",
        PUBLIC.len()
    );
    fs::write(route.join("shared-lib"), reply).unwrap_or_else(|e| unreachable!("{e}"));
    let port = TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .unwrap_or_else(|e| unreachable!("{e}"))
        .port();
    let child = Command::new("openssl")
        .args([
            "s_server",
            "-HTTP",
            "-cert",
            "../leaf.pem",
            "-key",
            "../leaf.key",
        ])
        .args(["-accept", &format!("127.0.0.1:{port}")])
        .current_dir(directory.join("www"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| unreachable!("the openssl command is required: {e}"));
    let server = TlsServer {
        child,
        url: format!("https://127.0.0.1:{port}"),
    };
    let started = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(started.elapsed() < Duration::from_secs(10), "no server");
        sleep(Duration::from_millis(50));
    }
    server
}

#[test]
fn a_ca_named_by_the_job_cannot_make_a_dependency_look_public() {
    let pki = Checkout::new("public-tls-pki");
    let server = tls_server(pki.root());
    let ca = pki.root().join("ca.pem");
    let ca = ca.to_string_lossy();
    let sources = [("dep", git("acme/shared-lib", SHA))];
    let (output, written) = public_sources(&sources, &server.url, &[("SSL_CERT_FILE", &ca)]);
    let text = everything(&output);
    assert!(output.status.success(), "{text}");
    assert_eq!(written, "verdicts={\"acme/shared-lib\":false}\n", "{text}");
    assert!(text.contains("UnknownIssuer"), "{text}");
}
