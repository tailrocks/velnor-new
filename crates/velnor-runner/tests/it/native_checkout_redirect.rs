// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, finish};
use crate::native_checkout_sink::{TlsSink, certificate};

struct Redirector {
    server: Child,
    port: u16,
}

impl Redirector {
    fn start(dir: &Path, origin: &str) -> Result<Self> {
        let (cert, key) = certificate(dir)?;
        let site = dir.join("site");
        let route = site.join("tailrocks/velnor-new.git/info");
        std::fs::create_dir_all(&route)?;
        std::fs::write(
            route.join("refs?service=git-upload-pack"),
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {origin}/tailrocks/velnor-new.git/info/refs?service=git-upload-pack\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        )?;
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let server = Command::new("openssl")
            .args(["s_server", "-quiet", "-HTTP", "-accept", &port.to_string()])
            .arg("-cert")
            .arg(&cert)
            .arg("-key")
            .arg(&key)
            .current_dir(&site)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("start openssl s_server")?;
        let redirector = Self { server, port };
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return Ok(redirector);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        bail!("openssl s_server did not listen on {port}")
    }

    fn url(&self) -> String {
        format!("https://127.0.0.1:{}", self.port)
    }
}

impl Drop for Redirector {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn pkt(text: &str) -> String {
    format!("{:04x}{text}", text.len() + 4)
}

fn advertisement(sha: &str) -> String {
    let capabilities = "multi_ack multi_ack_detailed thin-pack side-band-64k ofs-delta shallow allow-tip-sha1-in-want allow-reachable-sha1-in-want symref=HEAD:refs/heads/main";
    format!(
        "{}0000{}{}0000",
        pkt("# service=git-upload-pack\n"),
        pkt(&format!("{sha} HEAD\0{capabilities}\n")),
        pkt(&format!("{sha} refs/heads/main\n"))
    )
}

fn plain_http_git_server(sha: String) -> Result<(String, Receiver<String>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let origin = format!("http://{}", listener.local_addr()?);
    let (sender, seen) = channel();
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let mut head = Vec::new();
            let mut byte = [0_u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).into_owned();
            let reply = if head.starts_with("GET ") {
                let body = advertisement(&sha);
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/x-git-upload-pack-advertisement\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_owned()
            };
            let _ = stream.write_all(reply.as_bytes());
            let _ = sender.send(head);
        }
    });
    Ok((origin, seen))
}

fn wrapper(rig: &Rig) -> Result<()> {
    crate::native_checkout_env::wrapper_env(&rig.root, "export GIT_SSL_NO_VERIFY=1\n")
}

fn assert_not_followed_to_plain_http(edits: &[(&str, &str)]) -> Result<()> {
    let rig = Rig::new()?;
    let (target, seen) = plain_http_git_server(rig.head.clone())?;
    let redirector = Redirector::start(&rig.root, &target)?;
    let job = rig.job_edit("checkout_depth1", &rig.head, &redirector.url(), edits)?;
    wrapper(&rig)?;
    let ran = finish(rig.start(&job, &Scratch::new()?)?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    let requests: Vec<String> = seen.try_iter().collect();
    assert!(
        requests.is_empty(),
        "git followed the redirect to plain http:\n{}",
        requests.join("\n")
    );
    Ok(())
}

#[test]
fn an_https_server_cannot_redirect_the_token_to_plain_http() -> Result<()> {
    assert_not_followed_to_plain_http(&[])
}

#[test]
fn an_https_server_cannot_redirect_a_fetch_without_a_token_to_plain_http() -> Result<()> {
    assert_not_followed_to_plain_http(&[("checkout-token-value", "")])
}

#[test]
fn an_https_server_cannot_redirect_the_token_to_another_origin() -> Result<()> {
    let rig = Rig::new()?;
    let other_dir = rig.root.join("other");
    std::fs::create_dir_all(&other_dir).context("create the second endpoint directory")?;
    let other = TlsSink::start(&other_dir)?;
    let redirector = Redirector::start(&rig.root, &other.url())?;
    let job = rig.job("checkout_depth1", &rig.head, &redirector.url())?;
    wrapper(&rig)?;
    let runner = rig.start(&job, &Scratch::new()?)?;
    let ran = other.run_unvisited(runner)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    Ok(())
}
