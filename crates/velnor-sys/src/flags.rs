// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloneFlags(u32);

impl CloneFlags {
    pub const NOFOLLOW: Self = Self(0x0001);
    pub const NOOWNERCOPY: Self = Self(0x0002);

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }
}
