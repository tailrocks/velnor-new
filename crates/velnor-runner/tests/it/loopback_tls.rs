// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use rcgen::generate_simple_self_signed;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use std::io;
use std::net::TcpListener;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use tokio::sync::oneshot;
use tokio_rustls::TlsAcceptor;

pub(crate) struct LoopbackTls {
    port: u16,
    certificate: rustls::pki_types::CertificateDer<'static>,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl LoopbackTls {
    pub(crate) fn start() -> io::Result<LoopbackTls> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let certified = generate_simple_self_signed(vec!["127.0.0.1".to_owned()])
            .map_err(io::Error::other)?;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_no_client_auth()
            .with_single_cert(
                vec![certified.cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                    certified.signing_key.serialize_der(),
                )),
            )
            .map_err(io::Error::other)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(io::Error::other)?;
        let (shutdown, shutdown_rx) = oneshot::channel();
        let thread = thread::Builder::new()
            .name("loopback-tls".to_owned())
            .spawn(move || {
                runtime.block_on(async move {
                    let listener = match tokio::net::TcpListener::from_std(listener) {
                        Ok(listener) => listener,
                        Err(_) => return,
                    };
                    serve(listener, TlsAcceptor::from(Arc::new(config)), shutdown_rx).await;
                });
            })
            .map_err(io::Error::other)?;
        Ok(LoopbackTls {
            port,
            certificate: certified.cert.der().clone(),
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    pub(crate) fn url(&self) -> String {
        format!("https://127.0.0.1:{}/", self.port)
    }
}

async fn serve(
    listener: tokio::net::TcpListener,
    acceptor: TlsAcceptor,
    mut shutdown: oneshot::Receiver<()>,
) {
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    continue;
                };
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let _ = acceptor.accept(stream).await;
                });
            }
        }
    }
}

impl Drop for LoopbackTls {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[tokio::test]
async fn a_started_listener_owns_its_port() {
    let listener = LoopbackTls::start().unwrap();
    assert_eq!(
        listener.url(),
        format!("https://127.0.0.1:{}/", listener.port())
    );
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", listener.port()))
        .await
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(listener.certificate.clone()).unwrap();
    let config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let server_name = rustls::pki_types::ServerName::try_from("127.0.0.1").unwrap();
    let handshake = connector.connect(server_name, stream);
    let tls = tokio::time::timeout(std::time::Duration::from_secs(5), handshake)
        .await
        .unwrap()
        .unwrap();
    drop(tls);
    assert_eq!(
        TcpListener::bind(("127.0.0.1", listener.port()))
            .unwrap_err()
            .kind(),
        io::ErrorKind::AddrInUse
    );
}

#[test]
fn dropping_the_listener_frees_its_port() {
    let listener = LoopbackTls::start().unwrap();
    let port = listener.port();
    drop(listener);
    let rebound = TcpListener::bind(("127.0.0.1", port)).unwrap();
    drop(rebound);
}

#[test]
fn two_listeners_get_distinct_ports() {
    let first = LoopbackTls::start().unwrap();
    let second = LoopbackTls::start().unwrap();
    assert_ne!(first.port(), second.port());
}
