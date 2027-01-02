// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! The `v30.0` declarative keys: the `[bun]` raw table, `concurrency_cancel_pr`
//! and the top-level `mbx` / `mbx_remote` aliases.

use serde::Deserialize;
use velnor_model::{MbxMode, MbxRemote, RustCiConfig};

use crate::error::Reason;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawBun {
    pub(crate) tsrs_fast: Option<bool>,
    pub(crate) oxlint_threads: Option<u16>,
    pub(crate) formatter: Option<String>,
    pub(crate) test_parallel: Option<u16>,
    pub(crate) playwright_cache: Option<bool>,
    pub(crate) playwright_shards: Option<u16>,
}

pub(crate) fn invalid(key: &'static str, value: impl Into<String>) -> Reason {
    Reason::InvalidValue {
        key,
        value: value.into(),
    }
}

pub(crate) fn concurrency_cancel_pr(configured: Option<bool>) -> Result<bool, Reason> {
    match configured {
        Some(false) => Err(invalid(
            "concurrency_cancel_pr",
            "false is refused; cancelling superseded pull-request runs is mandatory",
        )),
        _ => Ok(true),
    }
}

pub(crate) fn mbx_mode(configured: Option<&str>) -> Result<Option<MbxMode>, Reason> {
    configured
        .map(|text| match text.trim() {
            "required" => Ok(MbxMode::Required),
            "default" => Ok(MbxMode::Default),
            "off" => Ok(MbxMode::Off),
            other => Err(invalid(
                "mbx",
                format!("{other:?} (use \"required\", \"default\" or \"off\")"),
            )),
        })
        .transpose()
}

pub(crate) fn mbx_remote(configured: Option<&str>) -> Result<Option<MbxRemote>, Reason> {
    configured
        .map(|text| match text.trim() {
            "off" => Ok(MbxRemote::Off),
            "github-actions" => Ok(MbxRemote::GithubActions),
            "cluster" => Ok(MbxRemote::Cluster),
            other => Err(invalid(
                "mbx_remote",
                format!("{other:?} (use \"off\", \"github-actions\" or \"cluster\")"),
            )),
        })
        .transpose()
}

pub(crate) struct V30Input {
    bun: Option<RawBun>,
    linker: Option<String>,
    gitleaks: Option<String>,
    concurrency: Option<bool>,
}

pub(crate) fn take(raw: &mut crate::config::RawConfig) -> V30Input {
    V30Input {
        bun: raw.bun.take(),
        linker: raw.linker.take(),
        gitleaks: raw.gitleaks.take(),
        concurrency: raw.concurrency_cancel_pr.take(),
    }
}

/// Applies the declared `v30.0` keys over `defaults` already present in `config`.
pub(crate) fn apply(raw: &V30Input, config: &mut RustCiConfig) -> Result<(), Reason> {
    config.concurrency_cancel_pr = concurrency_cancel_pr(raw.concurrency)?;
    if let Some(text) = raw.linker.as_deref() {
        config.linker = Some(RustCiConfig::parse_linker(text).ok_or_else(|| {
            invalid(
                "linker",
                format!("{text:?} ({})", RustCiConfig::LINKER_SYNTAX),
            )
        })?);
    }
    if let Some(text) = raw.gitleaks.as_deref() {
        config.gitleaks = RustCiConfig::parse_gitleaks(text).ok_or_else(|| {
            invalid(
                "gitleaks",
                format!(
                    "{text:?} (only \"strict\" is accepted: --ignore-gitleaks-allow is mandatory)"
                ),
            )
        })?;
    }
    if let Some(raw_bun) = raw.bun.as_ref() {
        if let Some(fast) = raw_bun.tsrs_fast {
            config
                .bun
                .set_tsrs_fast(fast)
                .map_err(|message| invalid("bun.tsrs_fast", message.to_owned()))?;
        }
        if let Some(threads) = raw_bun.oxlint_threads {
            config
                .bun
                .set_oxlint_threads(threads)
                .map_err(|message| invalid("bun.oxlint_threads", message.to_owned()))?;
        }
        if let Some(formatter) = raw_bun.formatter.as_deref() {
            config
                .bun
                .set_formatter(formatter)
                .map_err(|message| invalid("bun.formatter", message.to_owned()))?;
        }
        if let Some(parallel) = raw_bun.test_parallel {
            config
                .bun
                .set_test_parallel(parallel)
                .map_err(|message| invalid("bun.test_parallel", message.to_owned()))?;
        }
        if let Some(cache) = raw_bun.playwright_cache {
            config.bun.set_playwright_cache(cache);
        }
        if let Some(shards) = raw_bun.playwright_shards {
            config
                .bun
                .set_playwright_shards(shards)
                .map_err(|message| invalid("bun.playwright_shards", message.to_owned()))?;
        }
    }
    Ok(())
}
