// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use toml::{Table, Value};

use super::HomebrewError;

const INHERITABLE: [&str; 4] = ["description", "homepage", "license", "repository"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateMetadata {
    pub description: String,
    pub homepage: String,
    pub license: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaskMetadata {
    pub description: String,
    pub homepage: String,
}

impl From<CrateMetadata> for CaskMetadata {
    fn from(metadata: CrateMetadata) -> Self {
        Self {
            description: metadata.description,
            homepage: metadata.homepage,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestShape {
    pub inherits: bool,
    pub workspace: Option<String>,
    pub has_workspace_table: bool,
}

fn parse(path: &str, text: &str) -> Result<Table, HomebrewError> {
    text.parse::<Table>()
        .map_err(|_| HomebrewError::MalformedManifest {
            manifest: path.to_owned(),
        })
}

fn inherits_field(value: &Value) -> bool {
    value
        .as_table()
        .is_some_and(|table| table.get("workspace") == Some(&Value::Boolean(true)))
}

pub fn inspect_manifest(path: &str, text: &str) -> Result<ManifestShape, HomebrewError> {
    let table = parse(path, text)?;
    let package = table.get("package").and_then(Value::as_table);
    Ok(ManifestShape {
        inherits: package.is_some_and(|package| {
            INHERITABLE
                .iter()
                .any(|field| package.get(*field).is_some_and(inherits_field))
        }),
        workspace: package
            .and_then(|package| package.get("workspace"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        has_workspace_table: table.get("workspace").is_some_and(Value::is_table),
    })
}

fn load_package_tables(
    path: &str,
    manifest: &str,
    workspace: Option<(&str, &str)>,
) -> Result<(Table, Option<Table>), HomebrewError> {
    let member = parse(path, manifest)?;
    let inherited = workspace
        .map(|(workspace_path, text)| {
            parse(workspace_path, text).map(|table| {
                table
                    .get("workspace")
                    .and_then(Value::as_table)
                    .and_then(|workspace| workspace.get("package"))
                    .and_then(Value::as_table)
                    .cloned()
            })
        })
        .transpose()?
        .flatten();
    Ok((member, inherited))
}

fn manifest_field(member: &Table, inherited: Option<&Table>, name: &str) -> Option<String> {
    let package = member.get("package").and_then(Value::as_table)?;
    match package.get(name)? {
        Value::String(text) => Some(text.clone()),
        value if inherits_field(value) => inherited?.get(name)?.as_str().map(str::to_owned),
        _ => None,
    }
}

fn required_field(
    path: &str,
    name: &'static str,
    value: Option<String>,
) -> Result<String, HomebrewError> {
    value.ok_or_else(|| HomebrewError::MissingMetadata {
        field: name,
        manifest: path.to_owned(),
    })
}

impl CrateMetadata {
    pub fn from_manifests(
        path: &str,
        manifest: &str,
        workspace: Option<(&str, &str)>,
    ) -> Result<Self, HomebrewError> {
        let (member, inherited) = load_package_tables(path, manifest, workspace)?;
        let inherited = inherited.as_ref();
        Ok(Self {
            description: required_field(
                path,
                "description",
                manifest_field(&member, inherited, "description"),
            )?,
            homepage: required_field(
                path,
                "homepage",
                manifest_field(&member, inherited, "homepage")
                    .or_else(|| manifest_field(&member, inherited, "repository")),
            )?,
            license: required_field(
                path,
                "license",
                manifest_field(&member, inherited, "license"),
            )?,
        })
    }
}

impl CaskMetadata {
    pub fn from_manifests(
        path: &str,
        manifest: &str,
        workspace: Option<(&str, &str)>,
    ) -> Result<Self, HomebrewError> {
        let (member, inherited) = load_package_tables(path, manifest, workspace)?;
        let inherited = inherited.as_ref();
        Ok(Self {
            description: required_field(
                path,
                "description",
                manifest_field(&member, inherited, "description"),
            )?,
            homepage: required_field(
                path,
                "homepage",
                manifest_field(&member, inherited, "homepage")
                    .or_else(|| manifest_field(&member, inherited, "repository")),
            )?,
        })
    }
}
