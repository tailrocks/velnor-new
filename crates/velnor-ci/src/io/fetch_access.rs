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

    pub(super) fn online(self) -> bool {
        !matches!(self, Self::Offline)
    }
}
