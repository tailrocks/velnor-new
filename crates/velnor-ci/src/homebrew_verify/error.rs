// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::homebrew::UpdateError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemKind {
    #[default]
    Formula,
    Cask,
}

impl ItemKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Formula => "formula",
            Self::Cask => "cask",
        }
    }

    const fn dir(self) -> &'static str {
        match self {
            Self::Formula => "Formula",
            Self::Cask => "Casks",
        }
    }
}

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
    ListedCaskDeleted {
        name: String,
    },
    NotListed {
        kind: ItemKind,
        name: String,
    },
    NotGated {
        kind: ItemKind,
        name: String,
    },
    CoChange {
        path: String,
        kind: ItemKind,
        name: String,
    },
    Differs {
        kind: ItemKind,
        name: String,
        tag: String,
    },
    NothingNew {
        kind: ItemKind,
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
        kind: ItemKind,
        path: String,
        name: String,
    },
    ProposalScope {
        kind: ItemKind,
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
                "unexpected change {path}: only Formula/<name>.rb, Casks/<name>.rb, the tap configuration, the workflows, mise.toml, mise.lock, README.md, LICENSE, .gitignore and non-Ruby files under docs may change"
            ),
            Self::NotRegularFile { path } => write!(f, "{path} is not a regular file"),
            Self::NotUtf8 { path } => write!(f, "{path} is not UTF-8"),
            Self::ListedFormulaDeleted { name } => write!(
                f,
                "formula {name} is listed in .velnor/homebrew.toml, so it cannot be deleted"
            ),
            Self::ListedCaskDeleted { name } => write!(
                f,
                "cask {name} is listed in .velnor/homebrew.toml, so it cannot be deleted"
            ),
            Self::NotListed { kind, name } => {
                write!(
                    f,
                    "{} {name} is not listed in .velnor/homebrew.toml",
                    kind.label()
                )
            }
            Self::NotGated { kind, name } => write!(
                f,
                "{} {name} has no generated gate in formula-check.yml; run velnor-gen generate",
                kind.label()
            ),
            Self::CoChange { path, kind, name } => write!(
                f,
                "{path} changes together with the {} {name}; change the tap configuration, the workflows or the mise pins in a pull request of its own",
                kind.label()
            ),
            Self::Differs { kind, name, tag } => write!(
                f,
                "{} {name} differs from what velnor-ci homebrew update renders for {tag}",
                kind.label()
            ),
            Self::NothingNew { kind, name, tag } => {
                write!(
                    f,
                    "{} {name} changed but {tag} renders nothing new",
                    kind.label()
                )
            }
            Self::ResolverChange { path } => write!(
                f,
                "{path} can change which formula or cask an install name resolves to; change it in a pull request of its own that the owner reviews outside this gate"
            ),
            Self::CaseCollision { first, second } => write!(
                f,
                "{first} and {second} differ only in case, so they are one path on a case-insensitive file system"
            ),
            Self::ResolverShadow { kind, path, name } => write!(
                f,
                "{path} would resolve {name} to a different file than the verified {}/{name}.rb",
                kind.dir()
            ),
            Self::ProposalScope {
                kind,
                head_ref,
                name,
            } => {
                write!(f, "{head_ref} may change only {}/{name}.rb", kind.dir())
            }
            Self::Update { name, error } => write!(f, "{name}: {error}"),
        }
    }
}

impl std::error::Error for HomebrewVerifyError {}
