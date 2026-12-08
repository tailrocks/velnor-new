// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy)]
pub(super) enum Access<'a> {
    Offline,
    Anonymous,
    Token(&'a str),
}

impl<'a> Access<'a> {
    pub(super) fn token(self) -> Option<&'a str> {
        match self {
            Self::Token(token) => Some(token),
            Self::Offline | Self::Anonymous => None,
        }
    }

    pub(super) fn selects_compiler(self) -> bool {
        !matches!(self, Self::Anonymous)
    }

    pub(super) fn hint(self) -> &'static str {
        match self {
            Self::Token(_) => "",
            Self::Anonymous => "the opened sources and the restored caches lack a dependency",
            Self::Offline => super::fetch::FORK_HINT,
        }
    }
}
