// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::{Deserialize, Serialize};
use sha2::Sha256;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum MirrorIdentity {
    Managed {
        wrapper: String,
        config: String,
        config_digest: String,
        helper_digest: String,
    },
}

pub(super) fn hash(hasher: &mut Sha256, identity: Option<&MirrorIdentity>) {
    if let Some(MirrorIdentity::Managed {
        wrapper,
        config,
        config_digest,
        helper_digest,
    }) = identity
    {
        super::field(hasher, b"managed");
        for value in [wrapper, config, config_digest, helper_digest] {
            super::field(hasher, value.as_bytes());
        }
    }
}
