// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! The linker selector `mbx` 2.7.1 accepts in `MBX_LINKER` and
//! `linker.default`. The selector is validated at the configuration boundary so
//! generated workflows never emit a value the helper rejects at run time.

use std::path::Path;

/// A validated `MBX_LINKER` selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linker(String);

impl Linker {
    /// The canonical selector used on Linux self-hosted pools when `linker` is
    /// not configured.
    pub const DEFAULT_SELECTOR: &str = "rust-lld";

    /// The valid mbx 2.7.1 selector syntax named by every validation error.
    pub const SYNTAX: &str = "use \"rust-lld\", \"system\", \"mold@<version>\", \"wild@<version>\", or \"path:<absolute-path>\"";

    /// Parses a canonical mbx 2.7.1 linker selector.
    ///
    /// `mold` and `wild` must name an exact version, and `path:` must name an
    /// absolute executable path.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let selector = text.trim();
        if matches!(selector, "rust-lld" | "lld" | "system") {
            return Some(Self(selector.to_owned()));
        }
        if let Some(path) = selector.strip_prefix("path:") {
            return (!path.is_empty() && Path::new(path).is_absolute())
                .then(|| Self(selector.to_owned()));
        }
        let (name, version) = selector.split_once('@')?;
        if !matches!(name, "mold" | "wild") {
            return None;
        }
        let version = version.trim_start_matches('v');
        if version.is_empty() || matches!(version, "." | ".." | "latest") {
            return None;
        }
        if !version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
        {
            return None;
        }
        Some(Self(selector.to_owned()))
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
            "wild@..",
            "mold@../../escape",
            "mold@2.42.0/../x",
            "path:",
            "path:tools/mold",
            "path:./mold",
            "path:~/.local/bin/mold",
            "unknown@1.0.0",
            "",
        ] {
            assert!(Linker::parse(selector).is_none(), "{selector}");
        }
    }
}
