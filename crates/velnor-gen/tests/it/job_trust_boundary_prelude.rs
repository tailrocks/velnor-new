// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0


use serde_json::Value;

use crate::job_trust_boundary_location::current_file;

const IMAGES: &str = include_str!("../data/job-trust/images.txt");
const RELEASE_MINTS: &str = include_str!("../data/job-trust/release_mints.txt");
const KEY: &str = "release_app_private_key";
const MINT_PERMISSION: &str = "--permission=contents:write";

fn rows(table: &'static str) -> impl Iterator<Item = &'static str> {
    table.lines().filter(|line| !line.is_empty() && !line.starts_with('#'))
}

fn reviewed(image: &str) -> bool {
    image.contains("@sha256:") && !image.contains("${{") && rows(IMAGES).any(|row| row == image)
}

fn image_of(value: &Value) -> Option<&Value> {
    if value.is_string() { Some(value) } else { value.get("image") }
}

pub(crate) fn unreviewed_images(job: &Value) -> Vec<String> {
    let services = job["services"].as_object().into_iter().flatten().map(|(name, service)| (format!("service {name}"), service));
    let container = (!job["container"].is_null()).then(|| ("container".to_owned(), &job["container"]));
    services
        .chain(container)
        .filter_map(|(kind, value)| {
            let image = image_of(value).cloned().unwrap_or(Value::Null);
            if image.as_str().is_some_and(reviewed) { None } else { Some(format!("{kind} image {image}")) }
        })
        .collect()
}

pub(crate) fn unbound_release_mint(id: &str, job: &Value, workflow: &Value) -> bool {
    let text = format!("{job}{}", workflow["env"]).to_ascii_lowercase();
    let mints = text.contains(KEY) || (text.contains("app-token") && text.contains(MINT_PERMISSION));
    let file = current_file();
    mints && !rows(RELEASE_MINTS).any(|row| row.split_once('\t') == Some((file.as_str(), id)))
}

pub(crate) fn code_before_steps(id: &str, job: &Value, workflow: &Value) -> Vec<String> {
    let mut found = unreviewed_images(job);
    if unbound_release_mint(id, job, workflow) {
        found.push("the release App mint outside its recorded job".to_owned());
    }
    found
}
