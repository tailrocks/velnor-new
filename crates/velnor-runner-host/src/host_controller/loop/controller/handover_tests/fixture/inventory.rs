// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, fmt::Write};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::TestResult;

pub(super) const SOURCE_SHA: &str = "1111111111111111111111111111111111111111";
const WORKFLOW: &str = "name: ci\non: [push, pull_request]\njobs:\n  build:\n    runs-on: velnor-mac\n    steps:\n      - run: echo ok\n";

#[derive(Serialize)]
struct Context {
    event: &'static str,
    branch_filters: Vec<&'static str>,
    tag_filters: Vec<&'static str>,
    pull_request_base_branches: Vec<&'static str>,
}

#[derive(Serialize)]
struct InventoryJob {
    root_path: &'static str,
    workflow_path: &'static str,
    job_key: &'static str,
    role: &'static str,
    contexts: Vec<Context>,
    permissions_declared: bool,
    permissions: BTreeMap<&'static str, &'static str>,
    secrets: Vec<&'static str>,
    environments: Vec<&'static str>,
    condition_sha256: Option<&'static str>,
    concurrency: Option<&'static str>,
    needs: Vec<&'static str>,
}

#[derive(Serialize)]
struct InventoryWorkflow {
    path: &'static str,
    content_sha256: String,
    calls: Vec<&'static str>,
    jobs: Vec<InventoryJob>,
}

#[derive(Serialize)]
struct InventoryContent<'a> {
    schema_version: u32,
    generator_source_sha: &'a str,
    workflows: &'a [InventoryWorkflow],
}

#[derive(Serialize)]
struct InventoryEnvelope<'a> {
    schema_version: u32,
    generator_source_sha: &'a str,
    inventory_sha256: String,
    workflows: &'a [InventoryWorkflow],
}

fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

pub(super) fn json() -> TestResult<String> {
    let contexts = vec![
        Context {
            event: "push",
            branch_filters: vec!["main"],
            tag_filters: Vec::new(),
            pull_request_base_branches: Vec::new(),
        },
        Context {
            event: "pull_request",
            branch_filters: Vec::new(),
            tag_filters: Vec::new(),
            pull_request_base_branches: vec!["main"],
        },
    ];
    let workflows = vec![InventoryWorkflow {
        path: ".github/workflows/ci.yml",
        content_sha256: hex_sha256(WORKFLOW.as_bytes()),
        calls: Vec::new(),
        jobs: vec![InventoryJob {
            root_path: ".github/workflows/ci.yml",
            workflow_path: ".github/workflows/ci.yml",
            job_key: "build",
            role: "verification",
            contexts,
            permissions_declared: true,
            permissions: BTreeMap::from([("contents", "read")]),
            secrets: Vec::new(),
            environments: Vec::new(),
            condition_sha256: None,
            concurrency: None,
            needs: Vec::new(),
        }],
    }];
    let content = InventoryContent {
        schema_version: 1,
        generator_source_sha: SOURCE_SHA,
        workflows: &workflows,
    };
    let inventory_sha256 = hex_sha256(&serde_json::to_vec(&content)?);
    Ok(serde_json::to_string(&InventoryEnvelope {
        schema_version: 1,
        generator_source_sha: SOURCE_SHA,
        inventory_sha256,
        workflows: &workflows,
    })?)
}
