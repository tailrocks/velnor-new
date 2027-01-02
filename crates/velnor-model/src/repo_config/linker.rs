// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Component, Path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linker(String);

impl Linker {
    pub const DEFAULT_SELECTOR: &str = "rust-lld";

    pub const SYNTAX: &str = "use \"rust-lld\", \"system\", \"mold@<version>\", \"wild@<version>\", or \"path:<absolute-path>\"";

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.chars().any(char::is_control) {
            return None;
        }
        let selector = text.trim();
        if matches!(selector, "rust-lld" | "lld" | "system") {
            return Some(Self(selector.to_owned()));
        }
        if let Some(path) = selector.strip_prefix("path:") {
            let usable = !path.is_empty()
                && Path::new(path).is_absolute()
                && !path.chars().any(char::is_control)
                && !Path::new(path)
                    .components()
                    .any(|component| matches!(component, Component::ParentDir));
            return usable.then(|| Self(selector.to_owned()));
        }
        let (name, version) = selector.split_once('@')?;
        if !matches!(name, "mold" | "wild") {
            return None;
        }
        super::v30::SemanticVersion::parse(version).map(|_| Self(selector.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_selectors_parse() {
        for selector in [
            "rust-lld",
            "lld",
            "system",
            "mold@2.42.0",
            "mold@v2.42.0",
            "wild@0.10.0",
            "wild@0.10.0-rc.1+build",
            "path:/opt/bin/mold",
        ] {
            assert_eq!(
                Linker::parse(selector).as_ref().map(Linker::as_str),
                Some(selector),
                "{selector}"
            );
        }
    }

    #[test]
    fn bare_and_malformed_selectors_are_rejected() {
        for selector in [
            "mold",
            "wild",
            "ld",
            "mold@",
            "mold@latest",
            "mold@abc",
            "mold@-x",
            "mold@LATEST",
            "wild@..",
            "mold@../../escape",
            "mold@2.42.0/../x",
            "path:",
            "path:tools/mold",
            "path:./mold",
            "path:~/.local/bin/mold",
            "path:/opt/../bin/mold",
            "path:/opt/bin/mold\n",
            "path:/opt/bin/mold\0",
            "unknown@1.0.0",
            "",
        ] {
            assert!(Linker::parse(selector).is_none(), "{selector}");
        }
    }
}
