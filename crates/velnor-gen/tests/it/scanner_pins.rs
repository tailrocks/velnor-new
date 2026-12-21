// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use crate::setup_action::TestResult;

const SCANNERS: [(&str, &str); 3] = [
    ("gitleaks", "gitleaks/gitleaks"),
    ("betterleaks", "betterleaks/betterleaks"),
    ("kingfisher", "mongodb/kingfisher"),
];
const PLATFORMS: [(&str, &str); 2] = [("x64", "linux-x64"), ("arm64", "linux-arm64")];
const INSTALLER: &str = "scripts/install-secret-scanners.sh";

#[derive(Clone)]
struct Pins {
    installer: String,
    mise: String,
    lock: String,
}

impl Pins {
    fn of_the_repository() -> Result<Self, std::io::Error> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        Ok(Self {
            installer: fs::read_to_string(root.join(INSTALLER))?,
            mise: fs::read_to_string(root.join("mise.toml"))?,
            lock: fs::read_to_string(root.join("mise.lock"))?,
        })
    }

    fn version(&self, tool: &str) -> Result<&str, String> {
        let name = format!("{}_VERSION=", tool.to_uppercase());
        only(
            self.installer
                .lines()
                .filter_map(|line| line.trim().strip_prefix(&name)),
            &format!("{name} in {INSTALLER}"),
        )
    }

    fn checksum(&self, tool: &str, arch: &str) -> Result<&str, String> {
        let branch = only(
            self.installer
                .split(&format!("arch={arch}\n"))
                .skip(1)
                .filter_map(|rest| rest.split(";;").next()),
            &format!("arch={arch} branch in {INSTALLER}"),
        )?;
        let name = format!("{tool}_sha=");
        only(
            branch
                .lines()
                .filter_map(|line| line.trim().strip_prefix(&name)),
            &format!("{name} for {arch} in {INSTALLER}"),
        )
    }
}

fn only<'a>(mut values: impl Iterator<Item = &'a str>, what: &str) -> Result<&'a str, String> {
    match (values.next(), values.next()) {
        (Some(value), None) => Ok(value),
        _ => Err(format!("there must be exactly one {what}")),
    }
}

fn names(key: &str, tool: &str) -> bool {
    let key = key.split('[').next().unwrap_or(key);
    key.rsplit([':', '/']).next() == Some(tool)
}

fn foreign_assets(entry: &toml::Value, repository: &str, version: &str) -> Vec<String> {
    let release = format!("https://github.com/{repository}/releases/download/v{version}/");
    let api = format!("https://api.github.com/repos/{repository}/releases/assets/");
    let file = |name: &str| {
        !name.starts_with('.')
            && !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let mut found = Vec::new();
    for (key, asset) in entry.as_table().into_iter().flatten() {
        if key == "platforms" {
            found.push("must write each platform as one \"platforms.<name>\" key".to_owned());
        }
        if !key.starts_with("platforms.") {
            continue;
        }
        let url = asset.get("url").and_then(toml::Value::as_str);
        if !url
            .and_then(|url| url.strip_prefix(&release))
            .is_some_and(file)
        {
            found.push(format!("{key} is not from release {version}: {url:?}"));
        }
        if let Some(value) = asset.get("url_api")
            && !value
                .as_str()
                .and_then(|url| url.strip_prefix(&api))
                .is_some_and(file)
        {
            found.push(format!("{key} is not from {repository}: {value}"));
        }
    }
    found
}

fn differences(pins: &Pins) -> Result<Vec<String>, Box<dyn Error>> {
    let mise: toml::Table = toml::from_str(&pins.mise)?;
    let lock: toml::Table = toml::from_str(&pins.lock)?;
    let declared = mise["tools"].as_table().ok_or("mise.toml has no tools")?;
    let locked = lock["tools"].as_table().ok_or("mise.lock has no tools")?;
    let bare = |version: &str| version.trim_start_matches('v').to_owned();
    let mut found = Vec::new();
    for (tool, repository) in SCANNERS {
        let version = pins.version(tool)?;
        let keys: Vec<&String> = declared.keys().filter(|key| names(key, tool)).collect();
        if keys != [tool] {
            found.push(format!(
                "mise.toml must pin {tool} once, as {tool}: {keys:?}"
            ));
            continue;
        }
        let pin = declared[tool].as_str().map(bare);
        if pin.as_deref() != Some(version) {
            found.push(format!(
                "mise.toml pins {tool} {pin:?}, {INSTALLER} {version}"
            ));
        }
        let entries = locked.get(tool).and_then(toml::Value::as_array);
        let Some([entry]) = entries.map(Vec::as_slice) else {
            found.push(format!("mise.lock must hold {tool} exactly once"));
            continue;
        };
        let resolved = entry.get("version").and_then(toml::Value::as_str).map(bare);
        if resolved.as_deref() != Some(version) {
            found.push(format!(
                "mise.lock holds {tool} {resolved:?}, {INSTALLER} {version}"
            ));
        }
        found.extend(
            foreign_assets(entry, repository, version)
                .into_iter()
                .map(|fault| format!("mise.lock {tool} {fault}")),
        );
        for (arch, platform) in PLATFORMS {
            let installed = format!("sha256:{}", pins.checksum(tool, arch)?);
            let local = entry
                .get(format!("platforms.{platform}").as_str())
                .and_then(|asset| asset.get("checksum"))
                .and_then(toml::Value::as_str);
            if local != Some(installed.as_str()) {
                found.push(format!(
                    "mise.lock holds another {tool} {platform} archive than {INSTALLER}: {local:?}, {installed}"
                ));
            }
        }
    }
    Ok(found)
}

fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "{from} is not in the file");
    text.replace(from, to)
}

#[test]
fn the_local_secret_scanners_are_the_archives_that_ci_installs() -> TestResult {
    let found = differences(&Pins::of_the_repository()?)?;
    assert!(
        found.is_empty(),
        "change mise.toml, mise.lock and {INSTALLER} together: {found:#?}"
    );
    Ok(())
}

type Case = (&'static str, &'static str, Pins);

fn moved_versions(pins: &Pins, version: &str) -> Vec<Case> {
    let pin = format!("kingfisher = \"v{version}\"");
    let moved_in_mise = replaced(&pins.mise, &pin, "kingfisher = \"v0.0.1\"");
    let second_key = format!("{pin}\n\"github:mongodb/kingfisher\" = \"v0.0.1\"");
    vec![
        (
            "a version bumped in mise.toml alone",
            "mise.toml pins kingfisher",
            Pins {
                mise: moved_in_mise.clone(),
                ..pins.clone()
            },
        ),
        (
            "a second mise key for the tool",
            "mise.toml must pin kingfisher once",
            Pins {
                mise: replaced(&pins.mise, &pin, &second_key),
                ..pins.clone()
            },
        ),
        (
            "versions bumped together with a stale mise.lock",
            "mise.lock holds kingfisher",
            Pins {
                installer: replaced(
                    &pins.installer,
                    &format!("KINGFISHER_VERSION={version}"),
                    "KINGFISHER_VERSION=0.0.1",
                ),
                mise: moved_in_mise,
                ..pins.clone()
            },
        ),
        (
            "a tool missing from mise.lock",
            "mise.lock must hold kingfisher",
            Pins {
                lock: replaced(&pins.lock, "tools.kingfisher", "tools.other"),
                ..pins.clone()
            },
        ),
    ]
}

fn moved_archives(pins: &Pins) -> Result<Vec<Case>, String> {
    let other = "0".repeat(64);
    let mut cases = Vec::new();
    for (arch, platform) in PLATFORMS {
        let digest = pins.checksum("kingfisher", arch)?;
        cases.push((
            "another archive digest in the installer",
            platform,
            Pins {
                installer: replaced(&pins.installer, digest, &other),
                ..pins.clone()
            },
        ));
        cases.push((
            "another archive digest in mise.lock",
            platform,
            Pins {
                lock: replaced(&pins.lock, digest, &other),
                ..pins.clone()
            },
        ));
    }
    let version = pins.version("kingfisher")?;
    let macos = format!("/download/v{version}/kingfisher-darwin-arm64.tgz");
    cases.push((
        "a stale macOS entry in mise.lock",
        "macos-arm64",
        Pins {
            lock: replaced(
                &pins.lock,
                &macos,
                "/download/v0.0.1/kingfisher-darwin-arm64.tgz",
            ),
            ..pins.clone()
        },
    ));
    let github = format!("https://github.com/mongodb/kingfisher/releases{macos}");
    for (case, moved) in [
        (
            "a macOS entry on another host",
            format!("https://example.invalid/releases{macos}"),
        ),
        (
            "a macOS entry that leaves its release",
            format!(
                "https://github.com/mongodb/kingfisher/releases/download/v{version}/../v0.0.1/x"
            ),
        ),
    ] {
        cases.push((
            case,
            "macos-arm64",
            Pins {
                lock: replaced(&pins.lock, &github, &moved),
                ..pins.clone()
            },
        ));
    }
    cases.push((
        "a nested platform table in mise.lock",
        "one \"platforms.<name>\" key",
        Pins {
            lock: replaced(
                &pins.lock,
                "[[tools.kingfisher]]\n",
                "[[tools.kingfisher]]\nplatforms = {}\n",
            ),
            ..pins.clone()
        },
    ));
    Ok(cases)
}

#[test]
fn a_secret_scanner_pin_that_moves_alone_is_reported() -> TestResult {
    let pins = Pins::of_the_repository()?;
    let mut cases = moved_versions(&pins, pins.version("kingfisher")?);
    cases.extend(moved_archives(&pins)?);
    for (case, report, changed) in cases {
        let found = differences(&changed)?;
        assert!(
            found.iter().any(|line| line.contains(report)),
            "{case}: {found:#?}"
        );
    }
    Ok(())
}
