// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::sync::Arc;
use std::thread;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use crate::fetch::{Api, TestResult, serve_body, serve_redirect};
use crate::io::Repo as Checkout;

const TOKEN: &str = "ghs_job_token_must_not_be_sent";
const PRIVATE: &str = r#"{"message":"Not Found"}"#;
const PUBLIC: &str = r#"{"full_name":"acme/app","private":false,"visibility":"public"}"#;
const NONSTANDARD_NOT_FOUND: &str = r#"{"message":"Repository not found"}"#;
const CLOSED_PROXY: &str = "http://127.0.0.1:9";
const PROXY_VARIABLES: [&str; 6] = [
    "ALL_PROXY",
    "all_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
];
const CA_BUNDLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/data/tls/ca.pem");
const LEAF_CERTIFICATE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/data/tls/leaf.pem");
const LEAF_KEY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/it/data/tls/TEST-ONLY-not-a-secret-leaf-key.pem"
);

fn run_recheck(
    name: &str,
    status: u16,
    body: &str,
) -> Result<(Output, String, Api), Box<dyn std::error::Error>> {
    let api = serve_body(status, body)?;
    run_recheck_api(name, api, &[], &[])
}

fn run_recheck_api(
    name: &str,
    api: Api,
    flags: &[&str],
    extra_env: &[(&str, &str)],
) -> Result<(Output, String, Api), Box<dyn std::error::Error>> {
    let (output, written) = run_recheck_url(name, &api.url, flags, extra_env)?;
    Ok((output, written, api))
}

fn run_recheck_url(
    name: &str,
    url: &str,
    flags: &[&str],
    extra_env: &[(&str, &str)],
) -> Result<(Output, String), Box<dyn std::error::Error>> {
    let repo = Checkout::empty(name);
    let outputs = repo.root().join("github-output");
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .current_dir(repo.root())
        .args(["cache", "private-recheck"])
        .args(flags)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("GITHUB_OUTPUT", &outputs)
        .env("GITHUB_REPOSITORY", "acme/app")
        .env("GITHUB_TOKEN", TOKEN)
        .env("VELNOR_API_URL", url)
        .envs(extra_env.iter().copied())
        .output()?;
    let written = fs::read_to_string(outputs).unwrap_or_default();
    Ok((output, written))
}

fn assert_anonymous(api: &Api) -> TestResult {
    let requests = api.requests.lock().map_err(|error| error.to_string())?;
    assert_eq!(requests.as_slice(), ["get /repos/acme/app http/1.1 | "]);
    Ok(())
}

/// Serves `status` and `body` over TLS with the static leaf certificate, which the
/// `ca.pem` bundle signs. Returns the `https://` base URL.
fn serve_tls_body(status: u16, body: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut chain = Vec::new();
    for item in ureq::tls::parse_pem(&fs::read(LEAF_CERTIFICATE)?) {
        if let ureq::tls::PemItem::Certificate(certificate) = item? {
            chain.push(CertificateDer::from(certificate.der().to_vec()));
        }
    }
    let key_pem = fs::read(LEAF_KEY)?;
    let mut keys = ureq::tls::parse_pem(&key_pem);
    let Some(ureq::tls::PemItem::PrivateKey(key)) = keys.next().transpose()? else {
        return Err("the leaf key fixture holds no private key".into());
    };
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.der().to_vec()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = Arc::new(
        rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_single_cert(chain, key)?,
    );
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("https://{}", listener.local_addr()?);
    let body = body.to_owned();
    thread::spawn(move || {
        for tcp in listener.incoming() {
            let Ok(tcp) = tcp else { continue };
            let Ok(connection) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                continue;
            };
            let mut stream = rustls::StreamOwned::new(connection, tcp);
            let mut request = [0_u8; 4096];
            drop(stream.read(&mut request));
            drop(write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ));
            stream.conn.send_close_notify();
            drop(stream.flush());
        }
    });
    Ok(url)
}

#[test]
fn an_anonymous_lookup_that_hides_the_repository_allows_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("private-save-recheck", 404, PRIVATE)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=true\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN));
    assert_anonymous(&api)
}

#[test]
fn a_repository_that_is_public_at_save_time_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("public-save-recheck", 200, PUBLIC)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\n");
    assert_anonymous(&api)
}

#[test]
fn a_private_lookup_response_does_not_prove_anonymous_invisibility() -> TestResult {
    let private = r#"{"full_name":"acme/app","private":true}"#;
    let (output, written, api) = run_recheck("private-response-save-recheck", 200, private)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn an_unavailable_visibility_lookup_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) = run_recheck("failed-save-recheck", 500, "server error")?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn a_nonstandard_not_found_reply_refuses_the_private_cache_save() -> TestResult {
    let (output, written, api) =
        run_recheck("nonstandard-404-save-recheck", 404, NONSTANDARD_NOT_FOUND)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn a_redirect_refuses_the_private_cache_save_without_following_it() -> TestResult {
    let api = serve_redirect("/repos/acme/app")?;
    let (output, written, api) = run_recheck_api("redirect-save-recheck", api, &[], &[])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert_anonymous(&api)
}

#[test]
fn a_proxy_variable_alone_cannot_change_the_visibility_verdict() -> TestResult {
    for variable in PROXY_VARIABLES {
        let api = serve_body(404, PRIVATE)?;
        let name = format!("proxy-variable-{variable}");
        let (output, written, api) =
            run_recheck_api(&name, api, &[], &[(variable, CLOSED_PROXY)])?;
        assert!(output.status.success(), "{variable}: {output:?}");
        assert_eq!(written, "not_public=true\n", "{variable}");
        assert_anonymous(&api)?;
    }
    Ok(())
}

#[test]
fn a_proxy_that_answers_not_found_does_not_turn_a_public_repository_into_not_public() -> TestResult
{
    let proxy = serve_body(404, PRIVATE)?;
    let api = serve_body(200, PUBLIC)?;
    let (output, written, api) = run_recheck_api(
        "proxy-answers-not-found",
        api,
        &[],
        &[("ALL_PROXY", proxy.url.as_str())],
    )?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\n");
    assert_anonymous(&api)?;
    let proxied = proxy.requests.lock().map_err(|error| error.to_string())?;
    assert!(proxied.is_empty(), "{proxied:?}");
    Ok(())
}

#[test]
fn a_ca_bundle_from_the_job_environment_cannot_make_an_untrusted_server_hide_the_repository()
-> TestResult {
    let url = serve_tls_body(404, PRIVATE)?;
    let (output, written) =
        run_recheck_url("tls-bundle-from-env", &url, &[], &[("SSL_CERT_FILE", CA_BUNDLE)])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains(TOKEN));
    Ok(())
}

#[test]
fn a_tls_server_with_an_untrusted_certificate_is_unavailable_without_a_bundle() -> TestResult {
    let url = serve_tls_body(404, PRIVATE)?;
    let (output, written) = run_recheck_url("tls-without-bundle", &url, &[], &[])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=false\nunavailable=true\n");
    Ok(())
}

#[test]
fn a_producer_recheck_fails_when_the_visibility_lookup_is_unavailable() -> TestResult {
    let api = serve_body(500, "server error")?;
    let (output, written, api) =
        run_recheck_api("failed-producer-recheck", api, &["--fail-unavailable"], &[])?;
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("visibility lookup was unavailable"),
        "{output:?}"
    );
    assert!(!written.contains("not_public=true"), "{written}");
    assert_anonymous(&api)
}

#[test]
fn a_producer_recheck_still_allows_a_hidden_repository_to_save() -> TestResult {
    let api = serve_body(404, PRIVATE)?;
    let (output, written, api) =
        run_recheck_api("private-producer-recheck", api, &["--fail-unavailable"], &[])?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(written, "not_public=true\n");
    assert_anonymous(&api)
}
