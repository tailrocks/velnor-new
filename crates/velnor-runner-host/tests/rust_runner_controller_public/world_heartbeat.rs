// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use super::harness::World;

impl World {
    fn heartbeat(&self) -> Option<Value> {
        let text = std::fs::read_to_string(self.state.join("rust-runner-controller.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub(super) fn heartbeat_ms(&self) -> Option<u64> {
        self.heartbeat()?["updated_unix_ms"].as_u64()
    }

    pub(super) fn heartbeat_hash(&self) -> Option<String> {
        self.heartbeat()?["config_sha256"]
            .as_str()
            .map(str::to_owned)
    }

    pub(super) fn heartbeat_phase(&self) -> Option<String> {
        self.heartbeat()?["phase"].as_str().map(str::to_owned)
    }
}
