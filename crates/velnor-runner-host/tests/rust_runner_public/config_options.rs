// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::{HostConfig, HostError};

pub(crate) fn host_config(
    launch_mode: Option<&str>,
    platform: &str,
    name: &str,
    labels: &[&str],
) -> String {
    let labels = labels
        .iter()
        .map(|label| format!("\"{label}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let official = launch_mode != Some("rust-runner");
    let (resources, context, endpoint) = if official {
        (
            "[host.resources]\n\
             runner_cpu_millicores = 2000\n\
             runner_memory_bytes = 4294967296\n\
             dind_cpu_millicores = 1000\n\
             dind_memory_bytes = 2147483648\n\
             operational_memory_reserve_bytes = 1073741824\n",
            "context = \"orbstack\"\n",
            "endpoint = \"unix:///var/run/docker.sock\"\n",
        )
    } else {
        ("", "", "")
    };
    let launch_mode =
        launch_mode.map_or_else(String::new, |mode| format!("launch_mode = \"{mode}\"\n"));
    format!(
        "schema = 2\n\
         [[connections]]\n\
         connection_id = \"lab\"\n\
         repository_id = 42\n\
         repository = \"tailrocks/velnor-lab\"\n\
         credential_ref = \"keychain:com.tailrocks.velnor.host/lab\"\n\
         [connections.scale_set]\n\
         name = \"{name}\"\n\
         labels = [{labels}]\n\
         [connections.source_policy]\n\
         mode = \"branch_restricted\"\n\
         branches = [\"main\"]\n\
         tag_prefixes = []\n\
         events = [\"push\"]\n\
         pull_request_rules = []\n\
         [host]\n\
         {launch_mode}\
         max_jobs = 1\n\
         {resources}\
         [docker]\n\
         {context}\
         platform = \"{platform}\"\n\
         {endpoint}"
    )
}

pub(crate) const MAC_LABELS: [&str; 2] = ["velnor", "velnor-mac"];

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
