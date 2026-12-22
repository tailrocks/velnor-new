// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub const CARRY_JOB_MINUTES: u16 = 200;
pub const NO_PULL_REQUEST_RECORD: &str = "Record a verdict of no pull request";

const REAL: &str = "Record the verdict for pull request ";
const CARRIED: &str = "Record a carried verdict for pull request ";
const INTO: &str = " into ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    Real,
    Carried,
}

impl RecordKind {
    const fn prefix(self) -> &'static str {
        match self {
            Self::Real => REAL,
            Self::Carried => CARRIED,
        }
    }

    #[must_use]
    pub fn template(self) -> String {
        format!("{}{{0}}{INTO}{{1}}", self.prefix())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerdictRecord<'a> {
    pub kind: RecordKind,
    pub number: u64,
    pub base_ref: &'a str,
}

impl<'a> VerdictRecord<'a> {
    #[must_use]
    pub fn parse(step: &'a str) -> Option<Self> {
        [RecordKind::Real, RecordKind::Carried]
            .into_iter()
            .find_map(|kind| {
                let (number, base_ref) = step.strip_prefix(kind.prefix())?.split_once(INTO)?;
                (!base_ref.is_empty() && !base_ref.contains('*')).then_some(Self {
                    kind,
                    number: number.parse().ok()?,
                    base_ref,
                })
            })
    }
}
