// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use serde_json::{Value, json};
use velnor_ci::error::CiError;
use velnor_ci::github::{GitHub, GitHubWrite, Repo};
use velnor_ci::release_family::GitHubPost;
use velnor_ci::release_preview::{AssetReader, VersionVerifier};

use super::fake::{FakePreviewApi, FakePreviewState, FakeRef, FakeRelease, paginate, release_json};

impl FakePreviewApi {
    fn handle_get(&self, path: &str) -> Result<String, CiError> {
        let mut st = self.state();
        st.requests.push(("GET".to_owned(), path.to_owned()));
        let prefix = format!("/repos/{}", st.repo);
        let rest = path
            .strip_prefix(&prefix)
            .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
        if rest.is_empty() {
            return Ok(json!({ "id": 1, "default_branch": st.default_branch }).to_string());
        }
        if let Some(branch) = rest.strip_prefix("/branches/") {
            return Ok(get_branch(&st, branch));
        }
        if let Some(query) = rest.strip_prefix("/releases?") {
            return get_releases(&mut st, query);
        }
        if let Some(tail) = rest.strip_prefix("/releases/")
            && let Some((id_text, query)) = tail.split_once("/assets?")
        {
            return get_assets(&st, path, id_text, query);
        }
        if let Some(tag_prefix) = rest.strip_prefix("/git/matching-refs/tags/") {
            return Ok(get_matching_refs(&st, tag_prefix));
        }
        if let Some(tag) = rest.strip_prefix("/git/ref/tags/") {
            return get_exact_ref(&mut st, path, tag);
        }
        if let Some(sha) = rest.strip_prefix("/git/tags/") {
            return get_tag_object(&st, path, sha);
        }
        Err(CiError::missing(format!("GET {path}: http status: 404")))
    }
}

fn get_branch(st: &FakePreviewState, branch: &str) -> String {
    let decoded = branch
        .replace("%2F", "/")
        .replace("%23", "#")
        .replace("%26", "&");
    let name = st.branch_name_override.clone().unwrap_or(decoded);
    json!({
        "name": name,
        "commit": { "sha": st.branch_tip }
    })
    .to_string()
}

fn get_releases(st: &mut FakePreviewState, query: &str) -> Result<String, CiError> {
    let list_count = st
        .requests
        .iter()
        .filter(|(m, p)| m == "GET" && p.contains("/releases?per_page=100&page=1"))
        .count();
    if list_count >= 2
        && let Some(id) = st.remove_on_recheck_id.take()
    {
        st.releases.retain(|release| release.id != id);
    }
    if list_count >= 2
        && let Some((id, new_tag)) = st.retag_on_recheck.take()
        && let Some(release) = st.releases.iter_mut().find(|r| r.id == id)
    {
        release.tag_name = new_tag;
    }
    if let Some((hidden_id, left)) = st.hidden_release
        && left > 0
    {
        st.hidden_release = Some((hidden_id, left - 1));
        let visible: Vec<FakeRelease> = st
            .releases
            .iter()
            .filter(|release| release.id != hidden_id)
            .cloned()
            .collect();
        return paginate(&visible, query, release_json);
    }
    if let Some((hidden_id, 0)) = st.hidden_release.take() {
        st.draft_listed = st.releases.iter().any(|release| release.id == hidden_id);
    }
    paginate(&st.releases, query, release_json)
}

fn get_assets(
    st: &FakePreviewState,
    path: &str,
    id_text: &str,
    query: &str,
) -> Result<String, CiError> {
    let id: u64 = id_text
        .parse()
        .map_err(|_| CiError::missing(format!("GET {path}: http status: 404")))?;
    let release = st
        .releases
        .iter()
        .find(|item| item.id == id)
        .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
    paginate(&release.assets, query, |asset| {
        json!({
            "id": asset.id,
            "name": asset.name,
            "state": asset.state,
        })
    })
}

fn get_matching_refs(st: &FakePreviewState, tag_prefix: &str) -> String {
    let matching: Vec<Value> = st
        .refs
        .keys()
        .filter(|tag| tag.starts_with(tag_prefix))
        .map(|tag| json!({ "ref": format!("refs/tags/{tag}") }))
        .collect();
    Value::Array(matching).to_string()
}

fn get_exact_ref(st: &mut FakePreviewState, path: &str, tag: &str) -> Result<String, CiError> {
    let item = st
        .refs
        .get(tag)
        .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
    let response = json!({ "object": { "type": item.kind, "sha": item.sha } }).to_string();
    if let Some(rel) = st.inject_on_ref_lookup.take() {
        st.releases.push(rel);
    }
    Ok(response)
}

fn get_tag_object(st: &FakePreviewState, path: &str, sha: &str) -> Result<String, CiError> {
    let item = st
        .refs
        .values()
        .find(|item| item.kind == "tag" && item.sha == sha)
        .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
    if item.missing_tag_object {
        return Err(CiError::missing(format!("GET {path}: http status: 404")));
    }
    let (kind, target_sha) = item
        .tag_object
        .clone()
        .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
    Ok(json!({ "object": { "type": kind, "sha": target_sha } }).to_string())
}

impl GitHub for FakePreviewApi {
    fn get(&self, path: &str) -> Result<String, CiError> {
        self.handle_get(path)
    }
}

impl GitHubPost for FakePreviewApi {
    fn post(&self, path: &str, body: &str) -> Result<String, CiError> {
        let mut st = self.state();
        st.requests.push(("POST".to_owned(), path.to_owned()));
        st.posts.push((path.to_owned(), body.to_owned()));
        let parsed: Value = serde_json::from_str(body)
            .map_err(|error| CiError::new(format!("bad json: {error}")))?;
        if path.ends_with("/git/refs") {
            if let Some(ref msg) = st.refuse_ref_create {
                return Err(CiError::new(msg.clone()));
            }
            let tag = parsed["ref"]
                .as_str()
                .and_then(|r| r.strip_prefix("refs/tags/"))
                .unwrap_or_default()
                .to_owned();
            let sha = parsed["sha"].as_str().unwrap_or_default().to_owned();
            st.refs.insert(tag, FakeRef::commit(&sha));
            return Ok("{}".to_owned());
        }
        if path.ends_with("/releases") {
            st.next_id += 1;
            let id = st.next_id;
            st.releases.push(FakeRelease {
                id,
                tag_name: parsed["tag_name"].as_str().unwrap_or_default().to_owned(),
                name: parsed["name"].as_str().map(str::to_owned),
                draft: parsed["draft"].as_bool().unwrap_or(false),
                prerelease: parsed["prerelease"].as_bool().unwrap_or(false),
                created_at: "2026-12-01T00:00:00Z".to_owned(),
                published_at: None,
                author_login: Some("github-actions[bot]".to_owned()),
                author_type: Some("Bot".to_owned()),
                assets: Vec::new(),
            });
            if st.stale_lists_after_create > 0 {
                st.hidden_release = Some((id, st.stale_lists_after_create));
            }
            return Ok(json!({ "id": id }).to_string());
        }
        Err(CiError::new(format!("unexpected POST {path}")))
    }
}

impl GitHubWrite for FakePreviewApi {
    fn wait(&self, duration: Duration) {
        self.state().waited += duration;
    }

    fn upload(&self, _: &str, _: &[u8]) -> Result<String, CiError> {
        Err(CiError::new("unexpected upload"))
    }

    fn patch(&self, path: &str, _: &str) -> Result<String, CiError> {
        Err(CiError::new(format!("unexpected PATCH {path}")))
    }

    fn delete(&self, path: &str) -> Result<(), CiError> {
        let mut st = self.state();
        st.requests.push(("DELETE".to_owned(), path.to_owned()));
        st.deletes.push(path.to_owned());
        let prefix = format!("/repos/{}", st.repo);
        let rest = path
            .strip_prefix(&prefix)
            .ok_or_else(|| CiError::missing(format!("DELETE {path}: http status: 404")))?;
        if let Some(id_text) = rest.strip_prefix("/releases/") {
            if let Some(ref message) = st.refuse_release_delete {
                return Err(CiError::new(message.clone()));
            }
            let id: u64 = id_text
                .parse()
                .map_err(|_| CiError::missing(format!("DELETE {path}: http status: 404")))?;
            if let Some(pos) = st.releases.iter().position(|release| release.id == id) {
                st.releases.remove(pos);
                if let Some(rel) = st.inject_on_release_delete.take() {
                    st.releases.push(rel);
                }
                return Ok(());
            }
            return Err(CiError::missing(format!("DELETE {path}: http status: 404")));
        }
        if let Some(tag) = rest.strip_prefix("/git/refs/tags/") {
            if let Some(entry) = st.refs.get(tag).cloned()
                && let Some(status) = entry.delete_status
            {
                if status == 404 {
                    st.refs.remove(tag);
                    return Err(CiError::missing(format!("DELETE {path}: http status: 404")));
                }
                if entry.drop_on_422 {
                    st.refs.remove(tag);
                }
                return Err(CiError::new(format!(
                    "DELETE {path}: http status: {status}"
                )));
            }
            if st.refs.remove(tag).is_some() {
                return Ok(());
            }
            return Err(CiError::missing(format!("DELETE {path}: http status: 404")));
        }
        Err(CiError::missing(format!("DELETE {path}: http status: 404")))
    }
}

impl AssetReader for FakePreviewApi {
    fn read_version(&self, _: &Repo, asset_id: u64) -> Result<Vec<u8>, CiError> {
        self.state()
            .asset_bytes
            .get(&asset_id)
            .cloned()
            .ok_or_else(|| CiError::missing(format!("missing asset {asset_id}")))
    }
}

impl VersionVerifier for FakePreviewApi {
    fn verify(
        &self,
        repo: &Repo,
        bytes: &[u8],
        default_branch: &str,
        commit: &str,
    ) -> Result<(), CiError> {
        let mut st = self.state();
        st.verifier_calls.push((
            repo.to_string(),
            bytes.to_vec(),
            default_branch.to_owned(),
            commit.to_owned(),
        ));
        if let Some(ref error) = st.verifier_error {
            return Err(CiError::new(error.clone()));
        }
        Ok(())
    }
}
