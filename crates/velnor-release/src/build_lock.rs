// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::{Table, Value};
use velnor_model::{MBX_BACKEND, MisePlatform};

use crate::error::ReleaseError;

const ZIG_DOWNLOAD: &str = "https://ziglang.org/download/";
const ZIGBUILD_DOWNLOAD: &str = "https://github.com/rust-cross/cargo-zigbuild/releases/download/";
const ZIGBUILD_API: &str =
    "https://api.github.com/repos/rust-cross/cargo-zigbuild/releases/assets/";
const MBX_DOWNLOAD: &str = "https://github.com/jdx/mr-boxington/releases/download/";
const MBX_SIGNER: &str =
    "sigstore-oidc:https://github.com/jdx/mr-boxington/.github/workflows/release.yml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    Rust,
    Mbx,
    Zig,
    ZigBuild,
}

impl Role {
    const fn backend(self) -> &'static str {
        match self {
            Self::Rust => "core:rust",
            Self::Mbx => MBX_BACKEND,
            Self::Zig => "core:zig",
            Self::ZigBuild => "aqua:rust-cross/cargo-zigbuild",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Mbx => "mr-boxington",
            Self::Zig => "zig",
            Self::ZigBuild => "cargo-zigbuild",
        }
    }
}

pub(crate) fn plain(text: &str) -> bool {
    !text.is_empty()
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-'))
}

pub(crate) fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(crate) fn sha256(text: &str) -> Option<&str> {
    let hex = text.strip_prefix("sha256:")?;
    (hex.len() == 64
        && hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then_some(text)
}

fn file_under(url: &str, folder: &str) -> bool {
    url.strip_prefix(folder).is_some_and(plain)
}

fn canonical_url(role: Role, version: &str, url: &str) -> bool {
    let bare = version.strip_prefix('v').unwrap_or(version);
    match role {
        Role::Rust => false,
        Role::Zig => file_under(url, &format!("{ZIG_DOWNLOAD}{bare}/")),
        Role::ZigBuild => file_under(url, &format!("{ZIGBUILD_DOWNLOAD}v{bare}/")),
        Role::Mbx => file_under(url, &format!("{MBX_DOWNLOAD}v{bare}/")),
    }
}

fn origin(role: Role, field: &str, value: &str) -> ReleaseError {
    ReleaseError::BuildToolOrigin {
        tool: role.name().to_owned(),
        field: field.to_owned(),
        value: value.to_owned(),
    }
}

fn text<'a>(table: &'a Table, field: &str, role: Role) -> Result<&'a str, ReleaseError> {
    table
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| origin(role, field, ""))
}

pub(crate) fn row<'a>(
    lock: &'a Table,
    key: &str,
    version: &str,
    platform: &str,
) -> Option<&'a Table> {
    let bare = version.strip_prefix('v').unwrap_or(version);
    let tool = lock.get("tools")?.as_table()?.get(key)?;
    let rows: Vec<&Table> = match tool {
        Value::Array(items) => items.iter().filter_map(Value::as_table).collect(),
        Value::Table(table) => vec![table],
        _ => Vec::new(),
    };
    rows.into_iter().find(|row| {
        row.contains_key(platform)
            && (row
                .get("specifiers")
                .and_then(Value::as_array)
                .is_some_and(|found| found.iter().any(|item| item.as_str() == Some(version)))
                || row.get("version").and_then(Value::as_str) == Some(bare))
    })
}

fn platform_fields(
    role: Role,
    version: &str,
    platform: &Table,
) -> Result<Vec<String>, ReleaseError> {
    let checksum = text(platform, "checksum", role)?;
    let url = text(platform, "url", role)?;
    if sha256(checksum).is_none() {
        return Err(origin(role, "checksum", checksum));
    }
    if !canonical_url(role, version, url) {
        return Err(origin(role, "url", url));
    }
    let mut fields = vec![
        format!("checksum = \"{checksum}\""),
        format!("url = \"{url}\""),
    ];
    match role {
        Role::Zig => {
            if platform.get("provenance").and_then(Value::as_str) == Some("minisign") {
                fields.push("provenance = \"minisign\"".to_owned());
            }
        }
        Role::ZigBuild => {
            if platform.get("checksum_source").and_then(Value::as_str) == Some("mise-versions") {
                fields.push("checksum_source = \"mise-versions\"".to_owned());
            }
            if let Some(api) = platform.get("url_api").and_then(Value::as_str) {
                if !api.strip_prefix(ZIGBUILD_API).is_some_and(digits) {
                    return Err(origin(role, "url_api", api));
                }
                fields.push(format!("url_api = \"{api}\""));
            }
        }
        Role::Mbx => {
            let signer = text(platform, "signer", role)?;
            if signer != MBX_SIGNER {
                return Err(origin(role, "signer", signer));
            }
            fields.push(format!("signer = \"{signer}\""));
            if let Some(id) = platform
                .get("repository_ids")
                .and_then(Value::as_table)
                .and_then(|ids| ids.get("repository"))
                .and_then(Value::as_str)
            {
                if !digits(id) {
                    return Err(origin(role, "repository_ids", id));
                }
                fields.push(format!("repository_ids = {{ repository = \"{id}\" }}"));
            }
        }
        Role::Rust => {}
    }
    Ok(fields)
}

pub(crate) fn lock_entry(
    role: Role,
    key: &str,
    version: &str,
    lock: &Table,
    runner: &str,
) -> Result<String, ReleaseError> {
    let bare = version.strip_prefix('v').unwrap_or(version);
    let head = format!(
        "version = \"{bare}\", backend = \"{}\", specifiers = [\"{version}\"]",
        role.backend()
    );
    if role == Role::Rust {
        return Ok(format!("{{ {head} }}"));
    }
    let not_locked = || ReleaseError::BuildToolNotLocked {
        tool: role.name().to_owned(),
        runner: runner.to_owned(),
    };
    let platform_key = MisePlatform::runner(runner)
        .ok_or_else(not_locked)?
        .lock_key();
    let platform_name = format!("platforms.{platform_key}");
    let table = row(lock, key, version, &platform_name)
        .and_then(|found| found.get(&platform_name))
        .and_then(Value::as_table)
        .ok_or_else(not_locked)?;
    let fields = platform_fields(role, version, table)?.join(", ");
    Ok(format!(
        "{{ {head}, \"platforms.{platform_key}\" = {{ {fields} }} }}"
    ))
}
