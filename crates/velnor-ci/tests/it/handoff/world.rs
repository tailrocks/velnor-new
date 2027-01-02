// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use velnor_ci::handoff::{JobKey, rfc3339_utc, signing_message};
use velnor_ci::handoff_crypto::{public_of_signing, sign, signing_key};
use velnor_ci::handoff_recipients::decode_public;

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
        self.job_named(name, name)
    }

    pub(crate) fn job_named(&self, name: &str, directory: &str) -> Result<Job, Box<dyn Error>> {
        let job = Job {
            name: name.to_owned(),
            dir: self.repo.root().join(directory),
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
            .env("GITHUB_RUN_ATTEMPT", self.server.attempt().to_string())
            .env("GITHUB_TOKEN", "token")
            .env("GITHUB_API_URL", &self.server.url)
            .env("ACTIONS_RESULTS_URL", format!("{}/", self.server.url))
            .env("ACTIONS_RUNTIME_TOKEN", token_for_run())
            .env("RUNNER_TEMP", job.temp())
            .env("CARGO_HOME", job.cargo());
        command
    }

    pub(crate) fn keygen(&self, job: &Job) -> Result<[u8; 32], Box<dyn Error>> {
        let file = job.dir.join("github-output");
        if file.exists() {
            fs::remove_file(&file)?;
        }
        let output = run(self
            .base(job)
            .env("GITHUB_OUTPUT", &file)
            .args(["sources", "keygen"]))?;
        assert!(output.status.success(), "{output:?}");
        let written = fs::read_to_string(&file)?;
        let public = written
            .trim()
            .strip_prefix("public=")
            .ok_or("no public output")?
            .to_owned();
        assert_eq!(public.len(), 43, "{public}");
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        self.server.set_job(
            &job.name,
            "in_progress",
            None,
            Some(&rfc3339_utc(i64::try_from(now)?)),
        );
        self.server.set_steps(
            &job.name,
            &["Check out", &format!("velnor-key {public}")],
            0,
        );
        Ok(decode_public(&public).ok_or("the public key does not decode")?)
    }

    pub(crate) fn stage(
        &self,
        sealer: &Job,
        key: &str,
        cargo: &Path,
    ) -> Result<Output, Box<dyn Error>> {
        run(self
            .base(sealer)
            .env("CARGO_HOME", cargo)
            .args(["sources", "stage", "--job-key", key]))
    }

    pub(crate) fn stage_reduced_policy(
        &self,
        sealer: &Job,
        key: &str,
        cargo: &Path,
    ) -> Result<Output, Box<dyn Error>> {
        let path: Vec<PathBuf> = std::env::split_paths(&std::env::var("PATH").unwrap_or_default())
            .filter(|part| {
                let text = part.to_string_lossy();
                !text.contains("/mise/command-wrappers")
                    && !text.contains("/mise/shims")
                    && !text.contains("/mbx/")
            })
            .collect();
        let mut command = self.base(sealer);
        if let Ok(path) = std::env::join_paths(path) {
            command.env("PATH", path);
        }
        if let Ok(home) = std::env::var("HOME") {
            command.env("HOME", home);
        }
        if let Ok(rustup) = std::env::var("RUSTUP_HOME") {
            command.env("RUSTUP_HOME", rustup);
        }
        run(command.env("CARGO_HOME", cargo).args([
            "sources",
            "stage",
            "--job-key",
            key,
            "--reduced-policy",
        ]))
    }

    pub(crate) fn stage_empty(
        &self,
        sealer: &Job,
        key: &str,
        cargo: &Path,
    ) -> Result<Output, Box<dyn Error>> {
        run(self.base(sealer).env("CARGO_HOME", cargo).args([
            "sources",
            "stage",
            "--job-key",
            key,
            "--empty",
        ]))
    }

    pub(crate) fn seal(
        &self,
        job: &Job,
        recipients: &str,
        extra: &[&str],
    ) -> Result<Output, Box<dyn Error>> {
        let mut command = self.base(job);
        command
            .env("VELNOR_SOURCES_SIGNING_KEY", SIGNING_SEED)
            .env("VELNOR_SOURCES_RECIPIENTS", recipients)
            .args(["sources", "seal", "--into"])
            .arg(job.dir.join("out"))
            .args(["--recipients-env", "VELNOR_SOURCES_RECIPIENTS"]);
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

pub(crate) fn recipients(entries: &[(&str, &str, u32, &[usize])]) -> String {
    let list: Vec<serde_json::Value> = entries
        .iter()
        .map(|(key, name, timeout, assets)| {
            serde_json::json!({
                "job_key": key,
                "job_name": name,
                "timeout_minutes": timeout,
                "assets": assets,
            })
        })
        .collect();
    serde_json::Value::Array(list).to_string()
}
