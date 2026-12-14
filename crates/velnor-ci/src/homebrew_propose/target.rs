// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::{
    Existing, HomebrewKind, HomebrewTarget, ReleaseIdentity, parse_cask_release_urls,
    parse_release_urls,
};
use velnor_release::{CaskConfig, Channel, FormulaConfig, FormulaName, HomebrewError, SourceRepo};

const REF_PREFIX_FORMULA: &str = "refs/heads/velnor/formula/";
const REF_PREFIX_CASK: &str = "refs/heads/velnor/cask/";
pub(super) const FORMULA_DIR: &str = "Formula";
pub(super) const CASK_DIR: &str = "Casks";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TargetKind {
    Formula,
    Cask,
}

impl TargetKind {
    #[must_use]
    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Formula => FORMULA_DIR,
            Self::Cask => CASK_DIR,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Formula => "formula",
            Self::Cask => "cask",
        }
    }

    #[must_use]
    pub const fn ref_prefix(self) -> &'static str {
        match self {
            Self::Formula => REF_PREFIX_FORMULA,
            Self::Cask => REF_PREFIX_CASK,
        }
    }
}

pub trait ProposalTarget: HomebrewTarget {
    fn kind(&self) -> TargetKind;
    fn source_repo(&self) -> &SourceRepo;
    fn classify(&self, text: &str) -> Result<Existing, HomebrewError>;
    fn parse_urls(&self, text: &str) -> Result<ReleaseIdentity, HomebrewError>;
}

impl ProposalTarget for FormulaConfig {
    fn kind(&self) -> TargetKind {
        TargetKind::Formula
    }

    fn source_repo(&self) -> &SourceRepo {
        &self.source
    }

    fn classify(&self, text: &str) -> Result<Existing, HomebrewError> {
        Existing::classify(text, self)
    }

    fn parse_urls(&self, text: &str) -> Result<ReleaseIdentity, HomebrewError> {
        parse_release_urls(text, self)
    }
}

impl ProposalTarget for CaskConfig {
    fn kind(&self) -> TargetKind {
        TargetKind::Cask
    }

    fn source_repo(&self) -> &SourceRepo {
        &self.source
    }

    fn classify(&self, text: &str) -> Result<Existing, HomebrewError> {
        Existing::classify_cask(text, self)
    }

    fn parse_urls(&self, text: &str) -> Result<ReleaseIdentity, HomebrewError> {
        parse_cask_release_urls(text, self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CandidateTarget<'a> {
    Formula(&'a FormulaConfig),
    Cask(&'a CaskConfig),
}

impl HomebrewTarget for CandidateTarget<'_> {
    fn target_kind(&self) -> HomebrewKind {
        match self {
            Self::Formula(_) => HomebrewKind::Formula,
            Self::Cask(_) => HomebrewKind::Cask,
        }
    }

    fn name(&self) -> &FormulaName {
        match self {
            Self::Formula(formula) => &formula.name,
            Self::Cask(cask) => &cask.name,
        }
    }

    fn channel(&self) -> Channel {
        match self {
            Self::Formula(formula) => formula.channel,
            Self::Cask(cask) => cask.channel,
        }
    }
}

impl ProposalTarget for CandidateTarget<'_> {
    fn kind(&self) -> TargetKind {
        match self {
            Self::Formula(_) => TargetKind::Formula,
            Self::Cask(_) => TargetKind::Cask,
        }
    }

    fn source_repo(&self) -> &SourceRepo {
        match self {
            Self::Formula(formula) => &formula.source,
            Self::Cask(cask) => &cask.source,
        }
    }

    fn classify(&self, text: &str) -> Result<Existing, HomebrewError> {
        match self {
            Self::Formula(formula) => formula.classify(text),
            Self::Cask(cask) => cask.classify(text),
        }
    }

    fn parse_urls(&self, text: &str) -> Result<ReleaseIdentity, HomebrewError> {
        match self {
            Self::Formula(formula) => formula.parse_urls(text),
            Self::Cask(cask) => cask.parse_urls(text),
        }
    }
}
