// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::fixture::Scene;

pub(super) fn payload(scene: &Scene, head_ref: &str, head_repository: &str) -> String {
    let (base, head) = scene.event_shas();
    format!(
        "{{\"pull_request\":{{\"base\":{{\"sha\":\"{base}\"}},\"head\":{{\"ref\":\"{head_ref}\",\"sha\":\"{head}\",\"repo\":{{\"full_name\":\"{head_repository}\"}}}}}}}}"
    )
}
