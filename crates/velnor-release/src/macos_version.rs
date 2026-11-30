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
        let component =
            |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|byte| byte.is_ascii_digit());
        if !component(major) || !component(minor) {
            return None;
        }
        let major = major.parse().ok()?;
        let minor = minor.parse().ok()?;
        (major >= 10).then_some(Self { major, minor })
    }
}

impl fmt::Display for MacosVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}
