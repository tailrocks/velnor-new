// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_host::{PullRequestRule, RepositoryConnection, WorkflowEvent};

use super::connect::ConnectRequest;

pub(super) fn sample_config(
    request: &ConnectRequest<'_>,
    connection: &RepositoryConnection,
) -> String {
    let connection_id = toml_basic_string(connection.connection_id.as_str());
    let repository = toml_basic_string(&connection.repository);
    let credential_ref = toml_basic_string(&connection.credential_ref.to_string());
    let scale_set_name = toml_basic_string(connection.scale_set.name());
    let labels = toml_string_array(connection.scale_set.labels().iter().map(String::as_str));
    let branches = toml_string_array(connection.source_policy.branches.iter().map(String::as_str));
    let tag_prefixes = toml_string_array(
        connection
            .source_policy
            .tag_prefixes
            .iter()
            .map(String::as_str),
    );
    let events = toml_string_array(
        connection
            .source_policy
            .events
            .iter()
            .map(|event| event_name(*event)),
    );
    let source_policy_mode = match &connection.source_policy.mode {
        velnor_runner_host::SourcePolicyMode::Repository => "repository",
        velnor_runner_host::SourcePolicyMode::BranchRestricted => "branch_restricted",
    };
    let source_policy_mode = toml_basic_string(source_policy_mode);
    let pull_request_rules = toml_pull_request_rules(&connection.source_policy.pull_request_rules);
    let docker = docker_section(request);
    let resources = resources_section(request);
    let visibility = if connection.repository_visibility.is_private() {
        ""
    } else {
        "repository_visibility = \"public\"\n"
    };
    let registration = connection
        .organization
        .as_deref()
        .map_or_else(String::new, |org| {
            let group = connection
                .runner_group
                .as_deref()
                .map_or_else(String::new, |name| {
                    format!("runner_group = {}\n", toml_basic_string(name))
                });
            format!("organization = {}\n{group}", toml_basic_string(org))
        });
    format!(
        "schema = 2\n[[connections]]\nconnection_id = {connection_id}\nrepository_id = {}\nrepository = {repository}\ncredential_ref = {credential_ref}\n{visibility}{registration}[connections.scale_set]\nname = {scale_set_name}\nlabels = {labels}\n[connections.source_policy]\nmode = {source_policy_mode}\nbranches = {branches}\ntag_prefixes = {tag_prefixes}\nevents = {events}\npull_request_rules = {pull_request_rules}\n[host]\nlaunch_mode = \"{}\"\nmax_jobs = {}\n{resources}{docker}",
        connection.repository_id,
        request.launch_mode.as_str(),
        request.max_jobs.unwrap_or(1),
    )
}

fn resources_section(request: &ConnectRequest<'_>) -> String {
    let lines = [
        ("runner_cpu_millicores", request.runner_cpu_millicores),
        ("runner_memory_bytes", request.runner_memory_bytes),
        ("dind_cpu_millicores", request.dind_cpu_millicores),
        ("dind_memory_bytes", request.dind_memory_bytes),
        (
            "operational_memory_reserve_bytes",
            request.operational_memory_reserve_bytes,
        ),
    ]
    .into_iter()
    .filter_map(|(key, value)| value.map(|value| format!("{key} = {value}\n")))
    .collect::<String>();
    if lines.is_empty() {
        lines
    } else {
        format!("[host.resources]\n{lines}")
    }
}

fn docker_section(request: &ConnectRequest<'_>) -> String {
    let context = request
        .docker_context
        .or_else(|| request.endpoint.map(|_| "orbstack"))
        .map_or_else(String::new, |context| {
            format!("context = {}\n", toml_basic_string(context))
        });
    let endpoint = request.endpoint.map_or_else(String::new, |endpoint| {
        format!("endpoint = {}\n", toml_basic_string(endpoint))
    });
    format!(
        "[docker]\n{context}platform = {}\n{endpoint}",
        toml_basic_string(request.platform)
    )
}

fn event_name(event: WorkflowEvent) -> &'static str {
    match event {
        WorkflowEvent::PullRequest => "pull_request",
        WorkflowEvent::Push => "push",
        WorkflowEvent::MergeGroup => "merge_group",
        WorkflowEvent::Schedule => "schedule",
        WorkflowEvent::WorkflowDispatch => "workflow_dispatch",
        WorkflowEvent::Release => "release",
    }
}

fn toml_string_array<'a>(values: impl Iterator<Item = &'a str>) -> String {
    let values = values.map(toml_basic_string).collect::<Vec<_>>().join(", ");
    format!("[{values}]")
}

fn toml_pull_request_rules(rules: &[PullRequestRule]) -> String {
    let rules = rules
        .iter()
        .map(|rule| {
            let number = rule
                .number
                .map_or_else(String::new, |number| format!("number = {number}, "));
            let base_branch = toml_basic_string(&rule.base_branch);
            let head_branch = toml_basic_string(&rule.head_branch);
            format!(
                "{{ {number}base_repository_id = {}, base_branch = {base_branch}, head_repository_id = {}, head_branch = {head_branch} }}",
                rule.base_repository_id, rule.head_repository_id
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("[{rules}]")
}

fn toml_basic_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\u{8}' => escaped.push_str("\\b"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\u{c}' => escaped.push_str("\\f"),
            '\r' => escaped.push_str("\\r"),
            ch if ch.is_control() => {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                let codepoint = u32::from(ch);
                escaped.push_str("\\u");
                for shift in (0..4).rev() {
                    let digit = ((codepoint >> (shift * 4)) & 0xf) as usize;
                    escaped.push(char::from(HEX[digit]));
                }
            }
            ch => escaped.push(ch),
        }
    }
    format!("\"{escaped}\"")
}
