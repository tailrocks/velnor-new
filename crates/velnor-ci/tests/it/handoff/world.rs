// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use velnor_ci::handoff::{JobKey, signing_message};
use velnor_ci::handoff_crypto::{public_of_signing, sign, signing_key};

use super::server::{REPOSITORY, RUN, Server};
use crate::io::Repo;

pub(crate) type TestResult = Result<(), Box<dyn Error>>;

pub(crate) const SIGNING_SEED: &str =
    "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";
pub(crate) const OTHER_SEED: &str =
    "ffeeddccbbaa00998877665544332211ffeeddccbbaa00998877665544332211";
const DEADLINE: Duration = Duration::from_secs(90);

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").ok();
        text
    })
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub(crate) fn public_hex(seed: &str) -> String {
    let pair = signing_key(seed).unwrap_or_else(|e| unreachable!("{e}"));
    hex(&public_of_signing(&pair))
}

pub(crate) fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(bytes)
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
    writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner()
}

pub(crate) fn unzip(zip: &[u8], name: &str) -> Vec<u8> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(zip)).unwrap_or_else(|e| unreachable!("{e}"));
    let mut member = archive
        .by_name(name)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut bytes = Vec::new();
    member
        .read_to_end(&mut bytes)
        .unwrap_or_else(|e| unreachable!("{e}"));
    bytes
}

pub(crate) fn resign(sealed: &[u8], seed: &str, job: &str, run: u64, attempt: u32) -> Vec<u8> {
    let key = JobKey::parse(job).unwrap_or_else(|e| unreachable!("{e}"));
    let digest: [u8; 32] = Sha256::digest(sealed).into();
    let pair = signing_key(seed).unwrap_or_else(|e| unreachable!("{e}"));
    sign(&pair, &signing_message(&key, run, attempt, &digest))
}

pub(crate) fn copy_zip(sealed: &[u8], signature: &[u8]) -> Vec<u8> {
    zip_of(&[("sources.sealed", sealed), ("sources.sig", signature)])
}

pub(crate) fn token_for_run() -> String {
    use base64::Engine;
    let encode = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
    format!(
        "{}.{}.sig",
        encode("{}"),
        encode(r#"{"scp":"Actions.Results:run-backend:job-backend"}"#)
    )
}

pub(crate) struct World {
    pub(crate) repo: Repo,
    pub(crate) server: Server,
}

pub(crate) struct Job {
    pub(crate) name: String,
    pub(crate) dir: PathBuf,
}

impl Job {
    pub(crate) fn temp(&self) -> PathBuf {
        self.dir.join("temp")
    }

    pub(crate) fn cargo(&self) -> PathBuf {
        self.dir.join("cargo")
    }

    pub(crate) fn work(&self) -> PathBuf {
        self.dir.join("work")
    }
}

impl World {
    pub(crate) fn new(name: &str) -> Self {
        Self {
            repo: Repo::empty(name),
            server: Server::start(),
        }
    }

    pub(crate) fn job(&self, name: &str) -> Result<Job, Box<dyn Error>> {
        let job = Job {
            name: name.to_owned(),
            dir: self.repo.root().join(name),
        };
        for dir in [job.temp(), job.cargo(), job.work()] {
            fs::create_dir_all(dir)?;
        }
        Ok(job)
    }

    pub(crate) fn base(&self, job: &Job) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .current_dir(job.work())
            .env_clear()
            .env("GITHUB_REPOSITORY", REPOSITORY)
            .env("GITHUB_RUN_ID", RUN.to_string())
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("GITHUB_TOKEN", "token")
            .env("GITHUB_API_URL", &self.server.url)
            .env("ACTIONS_RESULTS_URL", format!("{}/", self.server.url))
            .env("ACTIONS_RUNTIME_TOKEN", token_for_run())
            .env("RUNNER_TEMP", job.temp())
            .env("CARGO_HOME", job.cargo());
        command
    }

    pub(crate) fn keygen(&self, job: &Job) -> Result<Vec<u8>, Box<dyn Error>> {
        let into = job.dir.join("key");
        let output = run(self
            .base(job)
            .args(["sources", "keygen", "--into"])
            .arg(&into))?;
        assert!(output.status.success(), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("private"));
        let text = fs::read_to_string(into.join("public.key"))?;
        self.server.put_artifact(
            &format!("velnor-key-{}-1", job.name),
            zip_of(&[("public.key", text.as_bytes())]),
        );
        Ok(text.trim().as_bytes().to_vec())
    }

    pub(crate) fn seal(
        &self,
        job: &Job,
        expect: &[&str],
        extra: &[&str],
    ) -> Result<Output, Box<dyn Error>> {
        let mut command = self.base(job);
        command
            .env("VELNOR_SOURCES_SIGNING_KEY", SIGNING_SEED)
            .args(["sources", "seal", "--into"])
            .arg(job.dir.join("out"));
        for expectation in expect {
            command.args(["--expect", expectation]);
        }
        command.args(extra);
        run(&mut command)
    }

    pub(crate) fn open(
        &self,
        job: &Job,
        job_key: &str,
        extra: &[&str],
    ) -> Result<Output, Box<dyn Error>> {
        let mut command = self.base(job);
        command
            .args(["sources", "open", "--from"])
            .arg(job.dir.join("from"))
            .args([
                "--public-key",
                &public_hex(SIGNING_SEED),
                "--job-key",
                job_key,
            ])
            .args(extra);
        run(&mut command)
    }
}

pub(crate) fn run(command: &mut Command) -> Result<Output, Box<dyn Error>> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let started = Instant::now();
    while child.try_wait()?.is_none() {
        if started.elapsed() > DEADLINE {
            child.kill()?;
            return Err("the command did not finish: it is waiting".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(child.wait_with_output()?)
}

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub(crate) fn write(path: &Path, bytes: &[u8]) -> TestResult {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}
