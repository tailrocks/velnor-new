// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod git;
mod graphql;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
pub use git::{
    CommitMeta, DiffTreeEntry, check_ordering, parse_diff_tree_raw, validate_proposal_commit,
};
pub use graphql::{
    DISABLE_AUTO_MERGE_MUTATION, ENABLE_AUTO_MERGE_MUTATION, GraphqlAutoMerge, GraphqlPullState,
    MERGE_PULL_REQUEST_MUTATION, PULL_GRAPHQL_QUERY, parse_pull_graphql, require_mutation_field,
};
use velnor_release::homebrew::{
    FormulaVersion, MAX_FORMULA_BYTES, ReleaseIdentity, parse_release_urls,
};
use velnor_release::{FormulaConfig, FormulaName, HomebrewConfig, SourceRepo, TapRepo};

use crate::error::CiError;
use crate::escape;

const REF_PREFIX: &str = "refs/heads/velnor/formula/";
const FORMULA_DIR: &str = "Formula";
const DIAGNOSTIC_LIMIT: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FormulaBranch(String);

impl FormulaBranch {
    #[must_use]
    pub fn for_formula(formula: &FormulaName) -> Self {
        Self(format!("{REF_PREFIX}{formula}"))
    }

    pub fn parse_ref(full_ref: &str) -> Result<Self, CiError> {
        let Some(suffix) = full_ref.strip_prefix(REF_PREFIX) else {
            return Err(CiError::new(format!(
                "ref {full_ref} must start with {REF_PREFIX}"
            )));
        };
        let formula = FormulaName::parse(suffix).map_err(|error| {
            CiError::new(format!(
                "ref {full_ref} does not name a valid formula: {error}"
            ))
        })?;
        Ok(Self::for_formula(&formula))
    }

    #[must_use]
    pub fn as_ref_name(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn branch_name(&self) -> &str {
        self.0.strip_prefix("refs/heads/").unwrap_or(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotIdentity {
    pub slug: String,
    pub id: u64,
}

impl BotIdentity {
    #[must_use]
    pub fn login(&self) -> String {
        format!("{}[bot]", self.slug)
    }

    #[must_use]
    pub fn email(&self) -> String {
        format!("{}+{}[bot]@users.noreply.github.com", self.id, self.slug)
    }

    #[must_use]
    pub fn trailer(&self) -> String {
        format!("Signed-off-by: {} <{}>", self.login(), self.email())
    }

    #[must_use]
    pub fn commit_subject(&self, formula: &FormulaName, version: &FormulaVersion) -> String {
        format!("{formula} {version}")
    }

    #[must_use]
    pub fn commit_message(&self, formula: &FormulaName, version: &FormulaVersion) -> String {
        format!("{formula} {version}\n\n{}\n", self.trailer())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CandidateFile<'a> {
    pub formula: &'a FormulaConfig,
    pub path: String,
    pub bytes: Vec<u8>,
    pub text: String,
    pub identity: ReleaseIdentity,
}

pub fn validate_candidate_entries(
    entries: Vec<(String, Vec<u8>)>,
    config: &HomebrewConfig,
) -> Result<Vec<CandidateFile<'_>>, CiError> {
    if entries.is_empty() {
        return Err(CiError::new("the candidate directory holds no formula"));
    }
    let mut validated = Vec::with_capacity(entries.len());
    for (path, bytes) in entries {
        let Some(stem) = path
            .strip_prefix(&format!("{FORMULA_DIR}/"))
            .and_then(|rest| rest.strip_suffix(".rb"))
        else {
            return Err(CiError::new(format!(
                "unexpected candidate {path}: only {FORMULA_DIR}/<name>.rb may be proposed"
            )));
        };
        let Ok(name) = FormulaName::parse(stem) else {
            return Err(CiError::new(format!(
                "unexpected candidate {path}: invalid formula name"
            )));
        };
        let Some(formula) = config.formulas.iter().find(|entry| entry.name == name) else {
            return Err(CiError::new(format!(
                "candidate {path} is not declared in .velnor/homebrew.toml"
            )));
        };
        if bytes.len() > MAX_FORMULA_BYTES {
            return Err(CiError::new(format!(
                "formula {name} exceeds {MAX_FORMULA_BYTES} bytes"
            )));
        }
        let text = String::from_utf8(bytes.clone())
            .map_err(|_| CiError::new(format!("candidate {path} is not UTF-8")))?;
        let identity = parse_release_urls(&text, formula).map_err(|_| {
            CiError::new(format!(
                "formula {name} has no consistent release version for {}",
                formula.source
            ))
        })?;
        validated.push(CandidateFile {
            formula,
            path,
            bytes,
            text,
            identity,
        });
    }
    validated.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(validated)
}

pub fn validate_server_url(server: &str) -> Result<String, CiError> {
    if server.is_empty() || server.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(CiError::new(
            "GITHUB_SERVER_URL must be an HTTPS origin or a file:// directory",
        ));
    }
    if server.contains('@') || server.contains('?') || server.contains('#') {
        return Err(CiError::new(
            "GITHUB_SERVER_URL must not carry credentials, query or fragment",
        ));
    }
    if let Some(rest) = server.strip_prefix("file://") {
        if rest.is_empty() || !rest.starts_with('/') {
            return Err(CiError::new(
                "file:// GITHUB_SERVER_URL must be an absolute path",
            ));
        }
        let trimmed = server.trim_end_matches('/');
        if trimmed == "file:" {
            return Ok("file:///".to_owned());
        }
        return Ok(trimmed.to_owned());
    }
    let uri = server.parse::<ureq::http::Uri>().map_err(|_| {
        CiError::new("GITHUB_SERVER_URL must be an HTTPS origin or a file:// directory")
    })?;
    let Some(authority) = uri.authority() else {
        return Err(CiError::new(
            "GITHUB_SERVER_URL must use HTTPS or file:// without credentials",
        ));
    };
    if uri.scheme_str() != Some("https") || uri.host().is_none() || uri.path() != "/" {
        return Err(CiError::new(
            "GITHUB_SERVER_URL must use HTTPS or file:// without credentials",
        ));
    }
    Ok(format!("https://{authority}"))
}

pub fn remote_url(server: &str, tap: &TapRepo) -> Result<String, CiError> {
    let base = validate_server_url(server)?;
    if base == "file:///" {
        Ok(format!("file:///{tap}.git"))
    } else {
        Ok(format!("{base}/{tap}.git"))
    }
}

pub fn pr_url(server: &str, tap: &TapRepo, number: u64) -> Result<String, CiError> {
    if number == 0 {
        return Err(CiError::new("pull request number must be positive"));
    }
    let base = validate_server_url(server)?;
    if base == "file:///" {
        Ok(format!("file:///{tap}/pull/{number}"))
    } else {
        Ok(format!("{base}/{tap}/pull/{number}"))
    }
}

#[must_use]
pub fn pr_body(source: &SourceRepo, tag: &str) -> String {
    format!("Source release: https://github.com/{source}/releases/tag/{tag}")
}

#[must_use]
pub fn git_extraheader_key(remote: &str) -> String {
    format!("http.{remote}.extraheader")
}

#[must_use]
pub fn git_extraheader_value(token: &str) -> (String, String) {
    let encoded = STANDARD.encode(format!("x-access-token:{token}"));
    let header = format!("AUTHORIZATION: basic {encoded}");
    (encoded, header)
}

#[must_use]
pub fn mask_lines(token: &str, encoded: &str) -> String {
    let mut out = String::new();
    if !encoded.is_empty() {
        out.push_str(&escape::command_line("add-mask", encoded));
    }
    if !token.is_empty() {
        out.push_str(&escape::command_line("add-mask", token));
    }
    out
}

#[must_use]
pub fn redact_diagnostic(text: &str, secrets: &[&str]) -> String {
    escape::redact_inert(text, secrets, DIAGNOSTIC_LIMIT)
}
