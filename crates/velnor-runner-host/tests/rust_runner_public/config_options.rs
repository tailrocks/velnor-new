// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::{HostConfig, HostError};

use super::{MAC_LABELS, host_config};

const RESOURCES: &str = "[host.resources]\n\
         runner_cpu_millicores = 2000\n\
         runner_memory_bytes = 4294967296\n\
         dind_cpu_millicores = 1000\n\
         dind_memory_bytes = 2147483648\n\
         operational_memory_reserve_bytes = 1073741824\n";
const CONTEXT: &str = "context = \"orbstack\"\n";
const ENDPOINT: &str = "endpoint = \"unix:///var/run/docker.sock\"\n";

fn rust_runner_text() -> String {
    host_config(
        Some("rust-runner"),
        "linux/arm64",
        "velnor-mac",
        &MAC_LABELS,
    )
}

fn official_runner_text() -> String {
    host_config(
        Some("official-runner"),
        "linux/amd64",
        "ubuntu-26.04-scale-set",
        &["velnor", "ubuntu-26.04-scale-set"],
    )
}

fn without(text: &str, piece: &str) -> String {
    text.replacen(piece, "", 1)
}

#[test]
fn rust_runner_config_needs_no_docker_endpoint_or_budgets() {
    assert!(HostConfig::parse_draft(&rust_runner_text()).is_ok());
}

#[test]
fn rust_runner_config_rejects_docker_and_budget_keys() {
    let bare = rust_runner_text();
    let rust_cases = [
        format!("{bare}{ENDPOINT}"),
        format!("{bare}{CONTEXT}"),
        bare.replacen("[docker]", &format!("{RESOURCES}[docker]"), 1),
    ];
    for text in &rust_cases {
        assert_eq!(
            HostConfig::parse_draft(text).err(),
            Some(HostError::Config),
            "{text}"
        );
    }
    let official = official_runner_text();
    assert!(HostConfig::parse(&official).is_ok());
    for piece in [ENDPOINT, CONTEXT, RESOURCES] {
        assert_eq!(
            HostConfig::parse(&without(&official, piece)).err(),
            Some(HostError::Config),
            "{piece}"
        );
    }
}
