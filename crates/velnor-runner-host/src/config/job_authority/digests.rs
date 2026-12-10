// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(untagged)]
pub(crate) enum ContentDigests {
    One(String),
    Two([String; 2]),
}

impl ContentDigests {
    pub(crate) fn one(digest: String) -> Self {
        Self::One(digest)
    }

    pub(crate) fn as_slice(&self) -> &[String] {
        match self {
            Self::One(digest) => std::slice::from_ref(digest),
            Self::Two(digests) => digests,
        }
    }

    pub(crate) fn admits(&self, digest: &str) -> bool {
        self.as_slice().iter().any(|approved| approved == digest)
    }

    pub(crate) fn is_ordered(&self) -> bool {
        self.as_slice().windows(2).all(|pair| pair[0] < pair[1])
    }

    pub(super) fn canonicalize(&mut self) {
        if let Self::Two(digests) = self {
            digests.sort();
        }
    }
}
