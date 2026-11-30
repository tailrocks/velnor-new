// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::error::CiError;

use super::crates_mirror::{CONFIG_ENV, DISABLE_ENV, failed, is_written_by_setup};
use super::crates_mirror_mbx::ENV as MBX_ENV;

const FILE: &str = "velnor-cargo-mode";

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Mirror {
    Off,
    On(PathBuf),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Mode {
    pub(super) mirror: Mirror,
    pub(super) mbx: bool,
    pub(super) evidence: Option<Evidence>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Evidence {
    config_digest: String,
    helper_digest: String,
}

#[allow(dead_code)]
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Proof {
    Plain,
    Managed {
        config: PathBuf,
        config_digest: String,
        helper_digest: String,
    },
}

pub(super) fn setup_evidence(config: &Path, expected: &[u8], wrapper: &Path) -> Option<Evidence> {
    let bytes = std::fs::read(config).ok()?;
    if bytes != expected || !is_written_by_setup(std::str::from_utf8(&bytes).ok()?) {
        return None;
    }
    let helper = std::fs::read(std::env::current_exe().ok()?).ok()?;
    if std::fs::read(wrapper).ok()? != helper {
        return None;
    }
    Some(Evidence {
        config_digest: velnor_rust::sha256_hex(&bytes),
        helper_digest: velnor_rust::sha256_hex(&helper),
    })
}

pub(super) fn write(directory: &Path, mode: &Mode) -> Result<(), CiError> {
    let config = match &mode.mirror {
        Mirror::On(config) if config.to_string_lossy().contains('\n') => {
            return Err(CiError::new("the mirror config path contains a newline"));
        }
        Mirror::On(config) => format!("config={}\n", config.to_string_lossy()),
        Mirror::Off => String::new(),
    };
    let evidence = mode.evidence.as_ref().map_or_else(String::new, |evidence| {
        format!(
            "config-sha256={}\nhelper-sha256={}\n",
            evidence.config_digest, evidence.helper_digest
        )
    });
    let text = format!(
        "mirror={}\nmbx={}\n{config}{evidence}",
        if mode.mirror == Mirror::Off {
            "off"
        } else {
            "on"
        },
        if mode.mbx { "required" } else { "none" }
    );
    let staged = directory.join(format!("{FILE}.tmp"));
    match std::fs::symlink_metadata(&staged) {
        Ok(metadata) if metadata.is_dir() => {
            return Err(CiError::new(format!(
                "{} is a directory, not a stale record",
                staged.display()
            )));
        }
        Ok(_) => std::fs::remove_file(&staged).map_err(|error| failed(&error))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(failed(&error)),
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&staged)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&staged, directory.join(FILE)))
        .map_err(|error| failed(&error))
}

fn env_requires_the_mirror() -> bool {
    let mbx = std::env::var_os(MBX_ENV).is_some_and(|value| !value.is_empty());
    let mirror = std::env::var_os(CONFIG_ENV).is_some_and(|value| !value.is_empty())
        && !std::env::var(DISABLE_ENV).is_ok_and(|value| value == "off");
    mbx || mirror
}

pub(super) fn recorded() -> Result<Option<Mode>, CiError> {
    let executable = std::env::current_exe()
        .ok()
        .and_then(|executable| std::fs::canonicalize(executable).ok());
    recorded_for(executable.as_deref(), env_requires_the_mirror())
}

fn recorded_for(
    executable: Option<&Path>,
    env_requires_the_mirror: bool,
) -> Result<Option<Mode>, CiError> {
    let Some(directory) = executable.and_then(Path::parent) else {
        if env_requires_the_mirror {
            return Err(CiError::new(
                "cannot locate the cargo wrapper's mode record, and the job env requires the crates mirror or mbx",
            ));
        }
        return Ok(None);
    };
    let candidates: Vec<PathBuf> = [Some(directory), directory.parent()]
        .into_iter()
        .flatten()
        .map(|directory| directory.join(FILE))
        .collect();
    for path in candidates {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                return parse(&text).map(Some).map_err(|reason| {
                    CiError::new(format!(
                        "{} is not a valid mode record: {reason}",
                        path.display()
                    ))
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed(&error)),
        }
    }
    if env_requires_the_mirror {
        return Err(CiError::new(format!(
            "no {FILE} mode record beside the cargo wrapper, and the job env requires the crates mirror or mbx"
        )));
    }
    Ok(None)
}

fn parse(text: &str) -> Result<Mode, &'static str> {
    let mut lines = text.lines();
    let mirror_on = match lines.next() {
        Some("mirror=on") => true,
        Some("mirror=off") => false,
        _ => return Err("expected mirror=on or mirror=off"),
    };
    let mbx = match lines.next() {
        Some("mbx=required") => true,
        Some("mbx=none") => false,
        _ => return Err("expected mbx=required or mbx=none"),
    };
    let mirror = if mirror_on {
        match lines.next().and_then(|line| line.strip_prefix("config=")) {
            Some(config) if Path::new(config).is_absolute() => Mirror::On(PathBuf::from(config)),
            _ => return Err("expected an absolute config=<path> after mirror=on"),
        }
    } else {
        Mirror::Off
    };
    let evidence = match (lines.next(), lines.next(), lines.next()) {
        (Some(config), Some(helper), None) => config
            .strip_prefix("config-sha256=")
            .zip(helper.strip_prefix("helper-sha256="))
            .filter(|(config, helper)| valid_digest(config) && valid_digest(helper))
            .map(|(config, helper)| Evidence {
                config_digest: config.to_owned(),
                helper_digest: helper.to_owned(),
            }),
        _ => None,
    };
    Ok(Mode {
        mirror,
        mbx,
        evidence,
    })
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[allow(dead_code)]
pub(super) fn proof(
    wrapper: Option<&Path>,
    helper: &Path,
    config: Option<&OsStr>,
    disabled: bool,
) -> Option<Proof> {
    let config = config.filter(|value| !value.is_empty());
    let Some(wrapper) = wrapper else {
        return (config.is_none()).then_some(Proof::Plain);
    };
    if std::fs::canonicalize(wrapper).ok()? != wrapper {
        return None;
    }
    let mode = recorded_for(Some(wrapper), false).ok()??;
    match mode.mirror {
        Mirror::Off if config.is_none() => Some(Proof::Plain),
        Mirror::Off => None,
        Mirror::On(path) => {
            if disabled || config? != path.as_os_str() || std::fs::canonicalize(&path).ok()? != path
            {
                return None;
            }
            let evidence = mode.evidence?;
            let bytes = std::fs::read(&path).ok()?;
            if !is_written_by_setup(std::str::from_utf8(&bytes).ok()?)
                || velnor_rust::sha256_hex(&bytes) != evidence.config_digest
            {
                return None;
            }
            let helper_bytes = std::fs::read(helper).ok()?;
            if velnor_rust::sha256_hex(&helper_bytes) != evidence.helper_digest
                || std::fs::read(wrapper).ok()? != helper_bytes
            {
                return None;
            }
            Some(Proof::Managed {
                config: path,
                config_digest: evidence.config_digest,
                helper_digest: evidence.helper_digest,
            })
        }
    }
}

pub(super) fn mirror_off() -> Result<bool, CiError> {
    let live_off = std::env::var(DISABLE_ENV).is_ok_and(|value| value == "off");
    match recorded()? {
        Some(Mode {
            mirror: Mirror::On(_),
            ..
        }) if live_off => Err(CiError::new(format!(
            "{DISABLE_ENV}=off is set in a job whose mirror setup chose the mirror; rerun the crates-mirror step with {DISABLE_ENV}=off instead"
        ))),
        Some(recorded) => Ok(recorded.mirror == Mirror::Off),
        None => Ok(live_off),
    }
}

pub(super) fn require_config(
    mirror_off: bool,
    config: Option<OsString>,
) -> Result<Option<OsString>, CiError> {
    let config = config.filter(|config| !config.is_empty());
    if let Some(Mode {
        mirror: Mirror::On(recorded),
        ..
    }) = recorded()?
    {
        return match config {
            Some(config) if names_the_same_file(&config, &recorded) => {
                Ok(Some(recorded.into_os_string()))
            }
            Some(config) => Err(CiError::new(format!(
                "{CONFIG_ENV} is {}, but the crates-mirror setup recorded {}",
                Path::new(&config).display(),
                recorded.display()
            ))),
            None => Err(CiError::new(format!(
                "missing {CONFIG_ENV} (unset or empty)"
            ))),
        };
    }
    if config.is_none() && !mirror_off {
        return Err(CiError::new(format!(
            "missing {CONFIG_ENV} (unset or empty)"
        )));
    }
    Ok(config)
}

fn names_the_same_file(config: &OsString, recorded: &Path) -> bool {
    config == recorded.as_os_str()
        || matches!(
            (std::fs::canonicalize(config), std::fs::canonicalize(recorded)),
            (Ok(config), Ok(recorded)) if config == recorded
        )
}

#[cfg(test)]
mod tests {
    use super::{Evidence, Mirror, Mode, Proof, parse, proof, recorded_for, write};

    #[test]
    fn an_unlocatable_wrapper_fails_closed_when_the_job_env_requires_the_mirror() {
        assert!(recorded_for(None, true).is_err());
    }

    #[test]
    fn a_missing_record_fails_closed_when_the_job_env_requires_the_mirror() {
        let wrapper = std::path::Path::new("/nonexistent-velnor-wrapper/bin/cargo");
        assert!(recorded_for(Some(wrapper), true).is_err());
        assert!(matches!(recorded_for(Some(wrapper), false), Ok(None)));
    }

    #[test]
    fn an_unlocatable_wrapper_falls_back_when_nothing_requires_the_mirror() {
        assert!(matches!(recorded_for(None, false), Ok(None)));
    }

    #[test]
    fn old_records_keep_their_mode_without_claiming_evidence() {
        let mode = parse("mirror=on\nmbx=none\nconfig=/tmp/config.toml\n")
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(matches!(mode.mirror, Mirror::On(_)));
        assert!(mode.evidence.is_none());
    }

    #[test]
    fn managed_proof_rejects_config_and_helper_drift() {
        let directory =
            std::env::temp_dir().join(format!("velnor-mirror-proof-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap_or_else(|error| panic!("{error}"));
        let directory = std::fs::canonicalize(directory).unwrap_or_else(|error| panic!("{error}"));
        let config = directory.join("config.toml");
        let wrapper = directory.join("cargo");
        let bytes = b"# velnor-ci crates-mirror owns this file\n[source.crates-io]\nreplace-with = \"velnor-crates-mirror\"\n[source.velnor-crates-mirror]\nregistry = \"https://example.invalid\"\n[http]\ncainfo = \"/ca\"\n";
        std::fs::write(&config, bytes).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&wrapper, b"helper").unwrap_or_else(|error| panic!("{error}"));
        let mode = Mode {
            mirror: Mirror::On(config.clone()),
            mbx: false,
            evidence: Some(Evidence {
                config_digest: velnor_rust::sha256_hex(bytes),
                helper_digest: velnor_rust::sha256_hex(b"helper"),
            }),
        };
        write(&directory, &mode).unwrap_or_else(|error| panic!("{error}"));
        let resolve = || proof(Some(&wrapper), &wrapper, Some(config.as_os_str()), false);
        assert!(matches!(resolve(), Some(Proof::Managed { .. })));
        std::fs::write(&config, [bytes.as_slice(), b"\n"].concat())
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(resolve().is_none());
        std::fs::write(&config, bytes).unwrap_or_else(|error| panic!("{error}"));
        std::fs::write(&wrapper, b"changed").unwrap_or_else(|error| panic!("{error}"));
        assert!(resolve().is_none());
        std::fs::remove_dir_all(directory).unwrap_or_else(|error| panic!("{error}"));
    }
}
