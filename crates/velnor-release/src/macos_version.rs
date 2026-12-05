// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MacosVersion {
    pub major: u16,
    pub minor: u8,
}

impl MacosVersion {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        let major = digits(major)?;
        let minor = digits(minor)?;
        (major >= 10).then_some(Self {
            major: u16::try_from(major).ok()?,
            minor: u8::try_from(minor).ok()?,
        })
    }
}

fn digits(part: &str) -> Option<u32> {
    let valid = (1..=2).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| part.parse().ok()).flatten()
}

impl fmt::Display for MacosVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}
