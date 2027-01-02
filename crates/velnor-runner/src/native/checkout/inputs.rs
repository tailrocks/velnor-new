// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::super::depth::{Depth, js_trim};
use crate::exec::{ExecError, InputValue, Inputs};

const INPUTS: [&str; 5] = [
    "fetch-depth",
    "persist-credentials",
    "ref",
    "sparse-checkout",
    "sparse-checkout-cone-mode",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Options {
    pub(super) depth: Depth,
    pub(super) reference: Option<String>,
    pub(super) sparse: Vec<String>,
    pub(super) cone: bool,
}

fn unsupported_input(name: &str) -> String {
    format!("actions/checkout input '{name}' is not supported by velnor-runner")
}

fn is_hex_40(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_ref(text: &str) -> Result<(), String> {
    if text.is_empty() || is_hex_40(text) {
        return Ok(());
    }
    let bad = text.starts_with('-')
        || text.ends_with('/')
        || std::path::Path::new(text)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lock"))
        || text.contains("..")
        || text.contains("//")
        || text.contains("@{")
        || text.chars().any(|ch| {
            ch.is_control()
                || ch.is_whitespace()
                || matches!(ch, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        });
    if bad {
        return Err(format!(
            "actions/checkout input 'ref' is not a valid git reference: '{text}'"
        ));
    }
    Ok(())
}

fn valid_cone(text: &str) -> Result<bool, String> {
    if text.is_empty() || text.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if text.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        Err(format!(
            "actions/checkout input 'sparse-checkout-cone-mode' must be true or false, got '{text}'"
        ))
    }
}

fn split_sparse(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| js_trim(line).to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

impl Options {
    pub(super) fn validate(inputs: &BTreeMap<String, InputValue>) -> Result<(), String> {
        let mut persist_false = false;
        for (name, value) in inputs {
            let key = name.to_ascii_lowercase();
            if !INPUTS.contains(&key.as_str()) {
                return Err(unsupported_input(name));
            }
            match (key.as_str(), value) {
                ("fetch-depth", InputValue::Literal(depth)) => {
                    Depth::parse(depth)?;
                }
                ("persist-credentials", InputValue::Literal(flag)) => {
                    persist_false = !js_trim(flag).eq_ignore_ascii_case("true");
                }
                ("persist-credentials", InputValue::Deferred) => persist_false = true,
                ("ref", InputValue::Literal(text)) => valid_ref(js_trim(text))?,
                ("sparse-checkout-cone-mode", InputValue::Literal(flag)) => {
                    valid_cone(js_trim(flag))?;
                }
                _ => {}
            }
        }
        if persist_false {
            Ok(())
        } else {
            Err("actions/checkout requires persist-credentials: false in velnor-runner".to_owned())
        }
    }

    pub(super) fn parse(inputs: &Inputs) -> Result<Self, ExecError> {
        let depth = Depth::parse(inputs.get("fetch-depth").map_or("", String::as_str))
            .map_err(ExecError::Unsupported)?;
        let reference = inputs
            .get("ref")
            .map(|text| js_trim(text).to_owned())
            .filter(|text| !text.is_empty());
        if let Some(reference) = &reference {
            valid_ref(reference).map_err(ExecError::Unsupported)?;
        }
        let sparse = inputs
            .get("sparse-checkout")
            .map_or_else(Vec::new, |text| split_sparse(text));
        let cone = inputs
            .get("sparse-checkout-cone-mode")
            .map_or(Ok(true), |flag| {
                valid_cone(js_trim(flag)).map_err(ExecError::Unsupported)
            })?;
        Ok(Self {
            depth,
            reference,
            sparse,
            cone,
        })
    }

    pub(super) const fn seeds_allowed(&self) -> bool {
        !matches!(self.depth, Depth::Full)
    }

    pub(super) fn depth_key(&self) -> String {
        match self.depth {
            Depth::Full => "full".to_owned(),
            Depth::Last(count) => format!("depth={count}"),
        }
    }
}
