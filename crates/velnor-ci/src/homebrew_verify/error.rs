// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::homebrew::UpdateError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomebrewVerifyError {
    Malformed(String),
    UnexpectedChange {
        path: String,
    },
    NotRegularFile {
        path: String,
    },
    NotUtf8 {
        path: String,
    },
    ListedFormulaDeleted {
        name: String,
    },
    NotListed {
        name: String,
    },
    NotGated {
        name: String,
    },
    CoChange {
        path: String,
        name: String,
    },
    Differs {
        name: String,
        tag: String,
    },
    NothingNew {
        name: String,
        tag: String,
    },
    ResolverChange {
        path: String,
    },
    CaseCollision {
        first: String,
        second: String,
    },
    ResolverShadow {
        path: String,
        name: String,
    },
    ProposalScope {
        head_ref: String,
        name: String,
    },
    Update {
        name: String,
        error: Box<UpdateError>,
    },
}

impl fmt::Display for HomebrewVerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(what) => f.write_str(what),
            Self::UnexpectedChange { path } => write!(
                f,
                "unexpected change {path}: only Formula/<name>.rb, the tap configuration, the workflows, README.md, LICENSE, .gitignore and non-Ruby files under docs may change"
            ),
            Self::NotRegularFile { path } => write!(f, "{path} is not a regular file"),
            Self::NotUtf8 { path } => write!(f, "{path} is not UTF-8"),
            Self::ListedFormulaDeleted { name } => write!(
                f,
                "formula {name} is listed in .velnor/homebrew.toml, so it cannot be deleted"
            ),
            Self::NotListed { name } => {
                write!(f, "formula {name} is not listed in .velnor/homebrew.toml")
            }
            Self::NotGated { name } => write!(
                f,
                "formula {name} has no generated gate in formula-check.yml; run velnor-gen generate"
            ),
            Self::CoChange { path, name } => write!(
                f,
                "{path} changes together with the formula {name}; change the tap configuration or the workflows in a pull request of its own"
            ),
            Self::Differs { name, tag } => write!(
                f,
                "formula {name} differs from what velnor-ci homebrew update renders for {tag}"
            ),
            Self::NothingNew { name, tag } => {
                write!(f, "formula {name} changed but {tag} renders nothing new")
            }
            Self::ResolverChange { path } => write!(
                f,
                "{path} can change which formula an install name resolves to; change it in a pull request of its own that the owner reviews outside this gate"
            ),
            Self::CaseCollision { first, second } => write!(
                f,
                "{first} and {second} differ only in case, so they are one path on a case-insensitive file system"
            ),
            Self::ResolverShadow { path, name } => write!(
                f,
                "{path} would resolve {name} to a different file than the verified Formula/{name}.rb"
            ),
            Self::ProposalScope { head_ref, name } => {
                write!(f, "{head_ref} may change only Formula/{name}.rb")
            }
            Self::Update { name, error } => write!(f, "{name}: {error}"),
        }
    }
}

impl std::error::Error for HomebrewVerifyError {}
