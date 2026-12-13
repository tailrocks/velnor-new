// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::homebrew::HomebrewTarget;
use velnor_release::{
    CaskConfig, Channel, FormulaConfig, FormulaName, ReleaseTarget, SourceRepo, TagForm,
};

use super::UpdateError;
use crate::release::PlainName;

pub(super) trait HomebrewSpec: HomebrewTarget {
    fn source_repo(&self) -> &SourceRepo;
    fn signer(&self) -> &str;
    fn tag_form(&self) -> &TagForm;
    fn assets(&self) -> &BTreeMap<ReleaseTarget, String>;
    fn valid_asset(&self, expanded: &str) -> bool;
    fn invalid_asset_error(&self, asset: String) -> UpdateError;
}

impl HomebrewSpec for FormulaConfig {
    fn source_repo(&self) -> &SourceRepo {
        &self.source
    }

    fn signer(&self) -> &str {
        &self.signer
    }

    fn tag_form(&self) -> &TagForm {
        &self.tag
    }

    fn assets(&self) -> &BTreeMap<ReleaseTarget, String> {
        &self.assets
    }

    fn valid_asset(&self, expanded: &str) -> bool {
        PlainName::new("file", expanded).is_ok() && expanded.ends_with(".tar.gz")
    }

    fn invalid_asset_error(&self, asset: String) -> UpdateError {
        UpdateError::InvalidAssetName {
            formula: self.name.to_string(),
            asset,
        }
    }
}

impl HomebrewSpec for CaskConfig {
    fn source_repo(&self) -> &SourceRepo {
        &self.source
    }

    fn signer(&self) -> &str {
        &self.signer
    }

    fn tag_form(&self) -> &TagForm {
        &self.tag
    }

    fn assets(&self) -> &BTreeMap<ReleaseTarget, String> {
        &self.assets
    }

    fn valid_asset(&self, expanded: &str) -> bool {
        let ext_ok = std::path::Path::new(expanded)
            .extension()
            .is_some_and(|ext| ext == "zip" || ext == "dmg");
        PlainName::new("file", expanded).is_ok() && ext_ok
    }

    fn invalid_asset_error(&self, asset: String) -> UpdateError {
        UpdateError::InvalidCaskAssetName {
            cask: self.name.to_string(),
            asset,
        }
    }
}

pub(super) fn spec_name<T: HomebrewSpec + ?Sized>(spec: &T) -> &FormulaName {
    spec.name()
}

pub(super) fn spec_channel<T: HomebrewSpec + ?Sized>(spec: &T) -> Channel {
    spec.channel()
}
