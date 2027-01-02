// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![expect(
    unreachable_pub,
    reason = "the types stay behind RustCiConfig fields and methods"
)]

//! The `v30.0` declarative defaults: Bun/Oxc soundness, the native linker and
//! the `mbx` floor. The types stay behind `RustCiConfig` fields; the parser in
//! `velnor-rust` validates them through the constructors here.

use std::fmt;

use super::RustCiConfig;

/// A `MAJOR.MINOR.PATCH` tool version, with an optional leading `v` and
/// pre-release or build suffix.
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

/// `mr-boxington` floor: `2.7.0` fixes `GHSA-wv47-h4rq-3qh3` in `build-server`
/// and `#1417`; `2.7.1` is the release the fleet pins.
pub const MBX_MINIMUM_VERSION: SemanticVersion = SemanticVersion::new(2, 7, 0);
/// `tsrs` floor for `oxc-project/tsrs#1481`.
pub const TSRS_MINIMUM_VERSION: SemanticVersion = SemanticVersion::new(7, 1, 2);
/// `oxlint-tsgolint` floor paired with the `tsrs` floor.
pub const OXLINT_TSGOLINT_MINIMUM_VERSION: SemanticVersion = SemanticVersion::new(7, 1, 2000);

/// Threads of the `oxlint` front end and of the `tsrs-lint` Rayon pool behind
/// it (`--threads=4` alone leaves the pool sized by the host).
pub const OXLINT_THREADS: u16 = 4;
pub const RAYON_NUM_THREADS: u16 = 4;
/// Parallel files and concurrent tests of `bun test`.
pub const BUN_TEST_CONCURRENCY: u16 = 4;
pub const BUN_PLAYWRIGHT_MAX_SHARDS: u16 = 16;
pub const BUN_MAX_THREADS: u16 = 64;

/// The native linker `mbx` selects through `linker.default` on Linux CI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linker {
    Mold,
    Wild,
}

impl Linker {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mold => "mold",
            Self::Wild => "wild",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "mold" => Some(Self::Mold),
            "wild" => Some(Self::Wild),
            _ => None,
        }
    }
}

/// The JavaScript formatter `velnor-gen` accepts for TypeScript repositories.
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

/// The `[bun]` table of `.velnor/rust-ci.toml`, with the `v30.0` defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BunConfig {
    /// Must stay `false`: `TSRS_FAST=0` on every blocking CI gate.
    pub tsrs_fast: bool,
    pub oxlint_threads: u16,
    pub formatter: BunFormatter,
    pub test_parallel: u16,
    pub playwright_cache: bool,
    /// Number of browser shards; `0` or `1` runs the suite unsharded.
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
    /// `TSRS_FAST=1` turns off type-aware linting; a blocking gate never opts in.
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

    /// The job-level environment of a Bun/TS job: `TSRS_FAST=0`, the `oxlint`
    /// thread cap and the `tsrs-lint` Rayon cap.
    #[must_use]
    pub fn ci_env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("TSRS_FAST", "0".to_owned()),
            ("OXLINT_THREADS", self.oxlint_threads.to_string()),
            ("RAYON_NUM_THREADS", RAYON_NUM_THREADS.to_string()),
        ]
    }
}

/// `gitleaks = "strict"`: the tree scan runs with `--ignore-gitleaks-allow`.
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
    /// True when `version` parses and is at least the `mr-boxington` floor.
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

    /// Default browser cache path of Playwright cache steps.
    #[must_use]
    pub const fn playwright_cache_path() -> &'static str {
        "~/.cache/ms-playwright"
    }

    /// `ms-playwright-<os>-<arch>-<version>` for the `actions/cache` key of a
    /// browser suite; the version is the resolved `playwright-core` version.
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

    /// `--shard=<index>/<total>` for one shard of a browser suite; sharding
    /// needs at least two shards and an index inside them.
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
