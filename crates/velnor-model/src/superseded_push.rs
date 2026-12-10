// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelSupersededPush {
    Off,
    On,
}

impl From<bool> for CancelSupersededPush {
    fn from(cancel: bool) -> Self {
        if cancel { Self::On } else { Self::Off }
    }
}
