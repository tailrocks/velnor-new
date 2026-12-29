// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::Path;

use velnor_render::SETUP_VELNOR_ACTION;

use crate::install_guard::Running;

pub(crate) type TestResult = Result<(), Box<dyn Error>>;

const REPOSITORY: &str = "tailrocks/velnor-new/";
const INSTALL_STEP: &str = "      - name: Install velnor-ci";
const TOOLS: &str = "/usr/bin:/bin";

pub(crate) const INSTALL_TOOLS: &[&str] = &[
    "bash", "cat", "chmod", "cp", "curl", "cut", "date", "env", "find", "gzip", "head", "mkdir",
    "mkfifo", "mktemp", "mv", "rm", "seq", "shasum", "sleep", "sort", "stat", "sync", "tail", "tar",
    "tee", "touch", "tr", "uname", "wc",
];

const SHELL_WORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "in", "function", "time", "set", "echo", "printf", "exit", "return", "break", "continue",
    "local", "read", "trap", "kill", "wait", "command", "shift", "test", "true", "false",
    "unset", "export", "ulimit", "cd", "eval", "exec",
];

pub(crate) fn program(name: &str) -> String {
    ["/usr/bin", "/bin"]
        .iter()
        .map(|dir| format!("{dir}/{name}"))
        .find(|path| Path::new(path).exists())
        .unwrap_or_else(|| name.to_owned())
}

pub(crate) fn pack(archive: &Path, directory: &Path, member: &str) -> TestResult {
    let status = std::process::Command::new(program("tar"))
        .arg("--create")
        .arg(format!("--use-compress-program={}", program("gzip")))
        .arg("--file")
        .arg(archive)
        .arg("--directory")
        .arg(directory)
        .arg(member)
        .status()?;
    if !status.success() {
        return Err(format!("tar could not pack {member}").into());
    }
    Ok(())
}

fn path_that_does_not_wait(work: &Path) -> Result<String, std::io::Error> {
    use std::os::unix::fs::PermissionsExt;

    let clock = work.join("clock");
    fs::create_dir_all(&clock)?;
    let sleep = clock.join("sleep");
    fs::write(&sleep, "#!/bin/sh\ncase \"$1\" in *.*) exec /bin/sleep \"$1\" ;; esac\n")?;
    fs::set_permissions(&sleep, fs::Permissions::from_mode(0o755))?;
    Ok(format!("{}:{TOOLS}", clock.display()))
}

fn indented_keys(text: &str, parent: &str, indent: usize) -> BTreeSet<String> {
    let pad = " ".repeat(indent);
    let header = format!("{pad}{parent}:");
    text.lines()
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| line.starts_with(&format!("{pad} ")))
        .filter_map(|line| {
            let rest = line.strip_prefix(&format!("{pad}  "))?;
            let (key, _) = rest.split_once(':')?;
            (!key.starts_with(' ')).then(|| key.to_owned())
        })
        .collect()
}

#[test]
fn the_action_declares_exactly_the_inputs_the_generated_install_step_passes() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let action_dir = SETUP_VELNOR_ACTION
        .strip_prefix(REPOSITORY)
        .ok_or("the setup action is not in this repository")?;
    let action = fs::read_to_string(root.join(action_dir).join("action.yml"))?;
    assert!(action.contains("using: composite"));

    let workflow = fs::read_to_string(
        root.join("generator/samples/helper-lock/expected/.github/workflows/ci.yml"),
    )?;
    let step: String = workflow
        .lines()
        .skip_while(|line| !line.starts_with(INSTALL_STEP))
        .enumerate()
        .take_while(|(index, line)| *index == 0 || line.starts_with("        "))
        .flat_map(|(_, line)| [line, "\n"])
        .collect();
    assert!(
        step.contains(&format!("uses: {SETUP_VELNOR_ACTION}@")),
        "{step}"
    );

    let declared = indented_keys(&action, "inputs", 0);
    let passed = indented_keys(&step, "with", 8);
    assert_eq!(passed.len(), 4, "{passed:?}");
    assert_eq!(declared, passed);
    Ok(())
}

fn install_script(action: &str) -> String {
    action
        .lines()
        .skip_while(|line| *line != "      run: |")
        .skip(1)
        .map(|line| line.strip_prefix("        ").unwrap_or(line))
        .flat_map(|line| [line, "\n"])
        .collect()
}

#[test]
fn the_binary_on_path_is_a_private_copy_that_a_change_to_the_tool_cache_cannot_reach() -> TestResult
{
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let action = fs::read_to_string(root.join("actions/setup-velnor/action.yml"))?;
    let script_text = install_script(&action);
    assert!(
        !script_text.contains("mktemp -d \"$versions"),
        "verified bytes are staged inside the shared tool cache"
    );
    let work = std::env::temp_dir().join(format!("velnor-gen-setup-action-{}", std::process::id()));
    fs::create_dir_all(&work)?;
    let releases = work.join("releases");
    let release = releases.join("rust-ci-v1.2.3");
    fs::create_dir_all(&release)?;
    let binary = b"#!/bin/sh\necho genuine\n";
    let packed = work.join("packed");
    fs::create_dir_all(&packed)?;
    fs::write(packed.join("velnor-ci"), binary)?;
    pack(&release.join(ARCHIVE), &packed, "velnor-ci")?;
    let digest = Command::new(program("shasum"))
        .args(["-a", "256"])
        .arg(release.join(ARCHIVE))
        .output()?
        .stdout;
    let digest = String::from_utf8(digest)?;
    let digest = digest.split_whitespace().next().ok_or("no digest")?;
    let (cache, temp) = (work.join("cache"), work.join("temp"));
    fs::create_dir_all(&temp)?;
    let path_file = work.join("path");
    let script = work.join("install.sh");
    fs::write(&script, script_text)?;
    let status = Command::new(program("bash"))
        .arg(&script)
        .env("VERSION", "1.2.3")
        .env("SHA256_LINUX_X64", digest)
        .env("SHA256_LINUX_ARM64", "")
        .env("RELEASES", format!("file://{}", releases.display()))
        .env("RUNNER_OS", "Linux")
        .env("RUNNER_ARCH", "X64")
        .env("RUNNER_TOOL_CACHE", &cache)
        .env("RUNNER_TEMP", &temp)
        .env("GITHUB_PATH", &path_file)
        .env("GITHUB_ENV", work.join("env"))
        .env("PATH", path_that_does_not_wait(&work)?)
        .status()?;
    assert!(status.success());
    let on_path = fs::read_to_string(&path_file)?;
    let installed = Path::new(on_path.trim()).join("velnor-ci");
    assert!(!fs::symlink_metadata(&installed)?.file_type().is_symlink());
    assert!(fs::metadata(&installed)?.permissions().mode() & 0o111 != 0);
    let cached = cache.join("velnor-ci/1.2.3/x64").join(ARCHIVE);
    fs::write(&cached, b"tampered archive\n")?;
    let copy = fs::read(&installed)?;
    fs::remove_dir_all(&work)?;
    assert_eq!(copy, binary);
    Ok(())
}

#[test]
fn no_run_block_of_the_action_expands_an_expression() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let action = fs::read_to_string(root.join("actions/setup-velnor/action.yml"))?;
    let script = install_script(&action);
    assert_ne!(script, "");
    assert!(
        !script.contains("${{"),
        "inputs must reach the script through env"
    );
    Ok(())
}

pub(crate) const ARCHIVE: &str = "velnor-ci-x86_64-unknown-linux-musl.tar.gz";

#[derive(Debug)]
pub(crate) struct Install {
    pub(crate) work: std::path::PathBuf,
    pub(crate) binary: &'static [u8],
}

impl Install {
    pub(crate) fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let work =
            std::env::temp_dir().join(format!("velnor-gen-{name}-{}", crate::io::unique_id()));
        let release = work.join("releases/rust-ci-v1.2.3");
        fs::create_dir_all(&release)?;
        fs::create_dir_all(work.join("temp"))?;
        let packed = work.join("packed");
        fs::create_dir_all(&packed)?;
        fs::write(packed.join("velnor-ci"), Self::BINARY)?;
        pack(&release.join(ARCHIVE), &packed, "velnor-ci")?;
        Ok(Self {
            work,
            binary: Self::BINARY,
        })
    }

    const BINARY: &'static [u8] = b"#!/bin/sh\necho genuine\n";

    pub(crate) fn archive_path(&self) -> std::path::PathBuf {
        self.work.join("releases/rust-ci-v1.2.3").join(ARCHIVE)
    }

    pub(crate) fn run(
        &self,
        cache: Option<&Path>,
        shim_dir: Option<&Path>,
    ) -> Result<std::process::ExitStatus, Box<dyn Error>> {
        self.spawn_with(cache, shim_dir, |_| {})?
            .wait_within(std::time::Duration::from_secs(30))?
            .ok_or_else(|| "the install script did not finish in 30 seconds".into())
    }

    pub(crate) fn spawn(
        &self,
        cache: Option<&Path>,
        configure: impl FnOnce(&mut std::process::Command),
    ) -> Result<Running, Box<dyn Error>> {
        self.spawn_with(cache, None, configure)
    }

    pub(crate) fn spawn_with(
        &self,
        cache: Option<&Path>,
        shim_dir: Option<&Path>,
        configure: impl FnOnce(&mut std::process::Command),
    ) -> Result<Running, Box<dyn Error>> {
        use std::process::Command;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let action = fs::read_to_string(root.join("actions/setup-velnor/action.yml"))?;
        let digest = Command::new(program("shasum"))
            .args(["-a", "256"])
            .arg(self.archive_path())
            .output()?
            .stdout;
        let digest = String::from_utf8(digest)?;
        let digest = digest.split_whitespace().next().ok_or("no digest")?;
        let script = self.work.join("install.sh");
        fs::write(&script, install_script(&action))?;
        let mut command = Command::new(program("bash"));
        command
            .arg(&script)
            .env("VERSION", "1.2.3")
            .env("SHA256_LINUX_X64", digest)
            .env("SHA256_LINUX_ARM64", "")
            .env(
                "RELEASES",
                format!("file://{}", self.work.join("releases").display()),
            )
            .env("RUNNER_OS", "Linux")
            .env("RUNNER_ARCH", "X64")
            .env("RUNNER_TEMP", self.work.join("temp"))
            .env("GITHUB_PATH", self.work.join("path"))
            .env("GITHUB_ENV", self.work.join("env"))
            .env("PATH", path_that_does_not_wait(&self.work)?)
            .env_remove("RUNNER_TOOL_CACHE");
        if let Some(cache) = cache {
            command.env("RUNNER_TOOL_CACHE", cache);
        }
        if let Some(shims) = shim_dir {
            let path = path_that_does_not_wait(&self.work)?;
            command.env("PATH", format!("{}:{path}", shims.display()));
        }
        configure(&mut command);
        Running::start(command, &self.work, std::time::Duration::from_secs(120))
    }

    pub(crate) fn installed(&self) -> Result<Vec<u8>, Box<dyn Error>> {
        let on_path = fs::read_to_string(self.work.join("path"))?;
        Ok(fs::read(Path::new(on_path.trim()).join("velnor-ci"))?)
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.work).ok();
    }
}

#[test]
fn the_install_script_runs_only_listed_tools() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let action = fs::read_to_string(root.join("actions/setup-velnor/action.yml"))?;
    let script = install_script(&action);
    let mut functions = BTreeSet::new();
    for line in script.lines() {
        if let Some(name) = line.trim().strip_suffix("() {") {
            functions.insert(name.to_owned());
        }
    }
    let mut unlisted = BTreeSet::new();
    for line in script.lines() {
        let line = line.trim_start();
        if line.starts_with('#') {
            continue;
        }
        let mut quoted = None;
        let mut word = String::new();
        let mut at_command = true;
        for ch in line.chars().chain([';']) {
            if let Some(q) = quoted {
                if ch == q {
                    quoted = None;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                quoted = Some(ch);
                at_command = false;
                continue;
            }
            if ch.is_alphanumeric() || "_-./$".contains(ch) {
                word.push(ch);
                continue;
            }
            if at_command && !word.is_empty() && ch != '=' && !word.contains('$') {
                let name = word.rsplit('/').next().unwrap_or(&word).to_owned();
                if !SHELL_WORDS.contains(&name.as_str())
                    && !functions.contains(&name)
                    && !INSTALL_TOOLS.contains(&name.as_str())
                    && ["/usr/bin", "/bin"]
                        .iter()
                        .any(|d| Path::new(&format!("{d}/{name}")).exists())
                {
                    unlisted.insert(name);
                }
            }
            if !word.is_empty() {
                at_command = false;
            }
            word.clear();
            if "|;&({\n".contains(ch) {
                at_command = true;
            }
        }
    }
    assert!(
        unlisted.is_empty(),
        "the install script runs {unlisted:?}, which INSTALL_TOOLS in setup_action.rs does not list"
    );
    Ok(())
}
