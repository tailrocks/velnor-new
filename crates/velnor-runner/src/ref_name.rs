// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;

pub(crate) fn qualified_ref(raw: &str) -> Cow<'_, str> {
    if raw.is_empty() || raw.starts_with("refs/") {
        Cow::Borrowed(raw)
    } else {
        Cow::Owned(format!("refs/heads/{raw}"))
    }
}
