// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![expect(
    unreachable_pub,
    reason = "the types stay behind RustCiConfig fields and methods"
)]

use std::fmt;

use super::{Linker, RustCiConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemanticVersion {
    major: u64,
    minor: u64,
    patch: u64,
}

impl SemanticVersion {
    #[must_use]
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        let core = text
            .split(['-', '+'])
            .next()
            .filter(|core| !core.is_empty())?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        (parts.next().is_none()).then_some(Self {
            major,
            minor,
            patch,
        })
    }

    #[must_use]
    pub const fn at_least(self, floor: Self) -> bool {
        self.major > floor.major
            || (self.major == floor.major
                && (self.minor > floor.minor
                    || (self.minor == floor.minor && self.patch >= floor.patch)))
    }
}

impl fmt::Display for SemanticVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

pub const MBX_MINIMUM_VERSION: SemanticVersion = SemanticVersion::new(2, 7, 0);
pub const TSRS_MINIMUM_VERSION: SemanticVersion = SemanticVersion::new(7, 1, 2);
pub const OXLINT_TSGOLINT_MINIMUM_VERSION: SemanticVersion = SemanticVersion::new(7, 1, 2000);

pub const OXLINT_THREADS: u16 = 4;
pub const RAYON_NUM_THREADS: u16 = 4;
pub const BUN_TEST_CONCURRENCY: u16 = 4;
pub const BUN_PLAYWRIGHT_MAX_SHARDS: u16 = 16;
pub const BUN_MAX_THREADS: u16 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BunFormatter {
    Oxfmt,
}

impl BunFormatter {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Oxfmt => "oxfmt",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "oxfmt" => Some(Self::Oxfmt),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BunConfig {
    pub tsrs_fast: bool,
    pub oxlint_threads: u16,
    pub formatter: BunFormatter,
    pub test_parallel: u16,
    pub playwright_cache: bool,
    pub playwright_shards: u16,
}

impl Default for BunConfig {
    fn default() -> Self {
        Self {
            tsrs_fast: false,
            oxlint_threads: OXLINT_THREADS,
            formatter: BunFormatter::Oxfmt,
            test_parallel: BUN_TEST_CONCURRENCY,
            playwright_cache: true,
            playwright_shards: 0,
        }
    }
}

impl BunConfig {
    pub fn set_tsrs_fast(&mut self, fast: bool) -> Result<(), &'static str> {
        if fast {
            return Err(
                "TSRS_FAST=1 is refused on CI gates (oxc-project/tsrs#1481); leave `tsrs_fast` unset or false",
            );
        }
        self.tsrs_fast = false;
        Ok(())
    }

    pub fn set_oxlint_threads(&mut self, threads: u16) -> Result<(), &'static str> {
        if threads == 0 || threads > BUN_MAX_THREADS {
            return Err("oxlint_threads must be between 1 and 64");
        }
        self.oxlint_threads = threads;
        Ok(())
    }

    pub fn set_formatter(&mut self, name: &str) -> Result<(), &'static str> {
        if name.trim().eq_ignore_ascii_case("prettier") {
            return Err(
                "prettier is refused; the formatter is oxfmt (set `formatter = \"oxfmt\"` or leave it out)",
            );
        }
        self.formatter =
            BunFormatter::parse(name).ok_or("formatter must be \"oxfmt\"; prettier is refused")?;
        Ok(())
    }

    pub fn set_test_parallel(&mut self, parallel: u16) -> Result<(), &'static str> {
        if parallel == 0 || parallel > BUN_MAX_THREADS {
            return Err("test_parallel must be between 1 and 64");
        }
        self.test_parallel = parallel;
        Ok(())
    }

    pub fn set_playwright_cache(&mut self, cache: bool) {
        self.playwright_cache = cache;
    }

    pub fn set_playwright_shards(&mut self, shards: u16) -> Result<(), &'static str> {
        if shards > BUN_PLAYWRIGHT_MAX_SHARDS {
            return Err("playwright_shards must be at most 16");
        }
        self.playwright_shards = shards;
        Ok(())
    }

    #[must_use]
    pub fn ci_env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("TSRS_FAST", "0".to_owned()),
            ("OXLINT_THREADS", self.oxlint_threads.to_string()),
            ("RAYON_NUM_THREADS", RAYON_NUM_THREADS.to_string()),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GitleaksMode {
    #[default]
    Strict,
}

impl GitleaksMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

impl RustCiConfig {
    pub const LINKER_SYNTAX: &'static str = Linker::SYNTAX;
    pub const DEFAULT_LINKER_SELECTOR: &'static str = Linker::DEFAULT_SELECTOR;

    #[must_use]
    pub fn mbx_version_supported(version: &str) -> bool {
        SemanticVersion::parse(version).is_some_and(|v| v.at_least(MBX_MINIMUM_VERSION))
    }

    #[must_use]
    pub fn tsrs_version_supported(version: &str) -> bool {
        SemanticVersion::parse(version).is_some_and(|v| v.at_least(TSRS_MINIMUM_VERSION))
    }

    #[must_use]
    pub fn oxlint_tsgolint_version_supported(version: &str) -> bool {
        SemanticVersion::parse(version).is_some_and(|v| v.at_least(OXLINT_TSGOLINT_MINIMUM_VERSION))
    }

    #[must_use]
    pub fn parse_linker(text: &str) -> Option<Linker> {
        Linker::parse(text)
    }

    #[must_use]
    pub fn parse_gitleaks(text: &str) -> Option<GitleaksMode> {
        GitleaksMode::parse(text)
    }

    #[must_use]
    pub fn parse_bun_formatter(text: &str) -> Option<BunFormatter> {
        BunFormatter::parse(text)
    }

    #[must_use]
    pub const fn playwright_cache_path() -> &'static str {
        "~/.cache/ms-playwright"
    }

    #[must_use]
    pub fn playwright_cache_key(os: &str, arch: &str, version: &str) -> Option<String> {
        let clean = |part: &str| !part.trim().is_empty() && !part.contains(['/', ' ']);
        (clean(os) && clean(arch) && clean(version)).then(|| {
            format!(
                "ms-playwright-{}-{}-{}",
                os.trim(),
                arch.trim(),
                version.trim()
            )
        })
    }

    #[must_use]
    pub fn bun_shard_arg(index: u16, total: u16) -> Option<String> {
        (total >= 2 && index >= 1 && index <= total).then(|| format!("--shard={index}/{total}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_version_parses_release_tags_and_suffixes() {
        assert_eq!(
            SemanticVersion::parse("v2.7.1"),
            Some(SemanticVersion::new(2, 7, 1))
        );
        assert_eq!(
            SemanticVersion::parse("7.1.2000"),
            Some(SemanticVersion::new(7, 1, 2000))
        );
        assert_eq!(
            SemanticVersion::parse("2.7.1-rc.1"),
            Some(SemanticVersion::new(2, 7, 1))
        );
        assert_eq!(SemanticVersion::parse("latest"), None);
        assert_eq!(SemanticVersion::parse("2.7"), None);
        assert!(SemanticVersion::parse("v2.7.1").is_some_and(|v| v.at_least(MBX_MINIMUM_VERSION)));
        assert!(!SemanticVersion::parse("2.6.1").is_some_and(|v| v.at_least(MBX_MINIMUM_VERSION)));
    }

    #[test]
    fn bun_defaults_cap_threads_and_refuse_prettier() {
        let mut bun = BunConfig::default();
        assert_eq!(bun.oxlint_threads, 4);
        assert_eq!(bun.test_parallel, 4);
        assert!(bun.playwright_cache);
        assert!(bun.set_tsrs_fast(true).is_err());
        assert!(bun.set_formatter("prettier").is_err());
        assert!(bun.set_formatter("oxfmt").is_ok());
        assert_eq!(
            bun.ci_env(),
            vec![
                ("TSRS_FAST", "0".to_owned()),
                ("OXLINT_THREADS", "4".to_owned()),
                ("RAYON_NUM_THREADS", "4".to_owned()),
            ]
        );
    }

    #[test]
    fn playwright_cache_keys_and_bun_shard_args_are_typed() {
        assert_eq!(
            RustCiConfig::playwright_cache_key("linux", "x64", "1.56.2"),
            Some("ms-playwright-linux-x64-1.56.2".to_owned())
        );
        assert_eq!(
            RustCiConfig::playwright_cache_key("linux", "", "1.56.2"),
            None
        );
        assert_eq!(
            RustCiConfig::bun_shard_arg(2, 4),
            Some("--shard=2/4".to_owned())
        );
        assert_eq!(RustCiConfig::bun_shard_arg(0, 4), None);
        assert_eq!(RustCiConfig::bun_shard_arg(1, 1), None);
        assert_eq!(RustCiConfig::bun_shard_arg(5, 4), None);
    }
}
