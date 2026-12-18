// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use velnor_ci::error::CiError;
use velnor_ci::github::Repo;
use velnor_ci::release_preview::PinSource;

pub(super) const COMMIT_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(super) const COMMIT_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
pub(super) const COMMIT_C: &str = "cccccccccccccccccccccccccccccccccccccccc";
pub(super) const COMMIT_D: &str = "dddddddddddddddddddddddddddddddddddddddd";
pub(super) const COMMIT_E: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
pub(super) const TAG_OBJECT_SHA: &str = "9999999999999999999999999999999999999999";

#[derive(Debug, Clone)]
pub(super) struct FakeAsset {
    pub(super) id: u64,
    pub(super) name: String,
    pub(super) state: String,
}

#[derive(Debug, Clone)]
pub(super) struct FakeRelease {
    pub(super) id: u64,
    pub(super) tag_name: String,
    pub(super) name: Option<String>,
    pub(super) draft: bool,
    pub(super) prerelease: bool,
    pub(super) created_at: String,
    pub(super) published_at: Option<String>,
    pub(super) author_login: Option<String>,
    pub(super) author_type: Option<String>,
    pub(super) assets: Vec<FakeAsset>,
}

#[derive(Debug, Clone)]
pub(super) struct FakeRef {
    pub(super) kind: String,
    pub(super) sha: String,
    pub(super) tag_object: Option<(String, String)>,
    pub(super) missing_tag_object: bool,
    pub(super) delete_status: Option<u16>,
    pub(super) drop_on_422: bool,
}

impl FakeRef {
    pub(super) fn commit(sha: &str) -> Self {
        Self {
            kind: "commit".to_owned(),
            sha: sha.to_owned(),
            tag_object: None,
            missing_tag_object: false,
            delete_status: None,
            drop_on_422: false,
        }
    }
}

pub(super) struct FakePreviewState {
    pub(super) repo: String,
    pub(super) default_branch: String,
    pub(super) branch_name_override: Option<String>,
    pub(super) branch_tip: String,
    pub(super) releases: Vec<FakeRelease>,
    pub(super) refs: BTreeMap<String, FakeRef>,
    pub(super) asset_bytes: BTreeMap<u64, Vec<u8>>,
    pub(super) requests: Vec<(String, String)>,
    pub(super) posts: Vec<(String, String)>,
    pub(super) deletes: Vec<String>,
    pub(super) verifier_calls: Vec<(String, Vec<u8>, String, String)>,
    pub(super) verifier_error: Option<String>,
    pub(super) refuse_ref_create: Option<String>,
    pub(super) next_id: u64,
    pub(super) remove_on_recheck_id: Option<u64>,
    pub(super) retag_on_recheck: Option<(u64, String)>,
    pub(super) inject_on_release_delete: Option<FakeRelease>,
    pub(super) inject_on_ref_lookup: Option<FakeRelease>,
    pub(super) stale_lists_after_create: usize,
    pub(super) hidden_release: Option<(u64, usize)>,
    pub(super) draft_listed: bool,
    pub(super) waited: Duration,
    pub(super) refuse_release_delete: Option<String>,
}

impl Default for FakePreviewState {
    fn default() -> Self {
        Self {
            repo: "acme/widget".to_owned(),
            default_branch: "main".to_owned(),
            branch_name_override: None,
            branch_tip: COMMIT_A.to_owned(),
            releases: Vec::new(),
            refs: BTreeMap::new(),
            asset_bytes: BTreeMap::new(),
            requests: Vec::new(),
            posts: Vec::new(),
            deletes: Vec::new(),
            verifier_calls: Vec::new(),
            verifier_error: None,
            refuse_ref_create: None,
            next_id: 100,
            remove_on_recheck_id: None,
            retag_on_recheck: None,
            inject_on_release_delete: None,
            inject_on_ref_lookup: None,
            stale_lists_after_create: 0,
            hidden_release: None,
            draft_listed: false,
            waited: Duration::ZERO,
            refuse_release_delete: None,
        }
    }
}

#[derive(Default)]
pub(super) struct FakePreviewApi {
    state: Mutex<FakePreviewState>,
}

impl FakePreviewApi {
    pub(super) fn new(repo: &str, branch: &str, tip: &str) -> Self {
        Self {
            state: Mutex::new(FakePreviewState {
                repo: repo.to_owned(),
                default_branch: branch.to_owned(),
                branch_tip: tip.to_owned(),
                ..FakePreviewState::default()
            }),
        }
    }

    pub(super) fn state(&self) -> MutexGuard<'_, FakePreviewState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn add_published_preview(
        &self,
        tag: &str,
        title: &str,
        created_at: &str,
        published_at: Option<&str>,
        commit: &str,
        archives: &[&str],
    ) -> u64 {
        let mut st = self.state();
        st.next_id += 1;
        let id = st.next_id;
        let mut assets = Vec::new();
        for name in archives
            .iter()
            .copied()
            .chain(["SHA256SUMS", "COMMIT", "VERSION"])
        {
            st.next_id += 1;
            let asset_id = st.next_id;
            if name == "VERSION" {
                st.asset_bytes
                    .insert(asset_id, format!("{title}\n").into_bytes());
            } else {
                st.asset_bytes.insert(asset_id, b"data".to_vec());
            }
            assets.push(FakeAsset {
                id: asset_id,
                name: name.to_owned(),
                state: "uploaded".to_owned(),
            });
        }
        st.releases.push(FakeRelease {
            id,
            tag_name: tag.to_owned(),
            name: Some(title.to_owned()),
            draft: false,
            prerelease: true,
            created_at: created_at.to_owned(),
            published_at: published_at.map(str::to_owned),
            author_login: Some("github-actions[bot]".to_owned()),
            author_type: Some("Bot".to_owned()),
            assets,
        });
        st.refs.insert(tag.to_owned(), FakeRef::commit(commit));
        id
    }
}

pub(super) fn paginate<T: Clone>(
    items: &[T],
    query: &str,
    map: impl Fn(&T) -> Value,
) -> Result<String, CiError> {
    let page: usize = query
        .strip_prefix("per_page=100&page=")
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| CiError::new(format!("unexpected query {query}")))?;
    let start = page.saturating_sub(1).saturating_mul(100).min(items.len());
    let end = start.saturating_add(100).min(items.len());
    Ok(Value::Array(items[start..end].iter().map(map).collect()).to_string())
}

pub(super) fn release_json(release: &FakeRelease) -> Value {
    let author = release
        .author_login
        .as_ref()
        .zip(release.author_type.as_ref())
        .map(|(login, kind)| json!({ "login": login, "type": kind }));
    json!({
        "id": release.id,
        "tag_name": release.tag_name,
        "name": release.name,
        "draft": release.draft,
        "prerelease": release.prerelease,
        "created_at": release.created_at,
        "published_at": release.published_at,
        "author": author,
    })
}

pub(super) fn repo() -> Repo {
    Repo::parse("acme/widget").unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) fn tag_of(commit: &str) -> String {
    format!("preview-{commit}")
}

pub(super) struct StateTriggeredPins<'a> {
    pub(super) api: &'a FakePreviewApi,
    pub(super) on_recheck: Result<BTreeSet<String>, CiError>,
    pub(super) on_after_release_delete: Option<Result<BTreeSet<String>, CiError>>,
}

impl PinSource for StateTriggeredPins<'_> {
    fn pins(&self) -> Result<BTreeSet<String>, CiError> {
        let st = self.api.state();
        let release_lists = st
            .requests
            .iter()
            .filter(|(m, p)| m == "GET" && p.contains("/releases?per_page=100&page=1"))
            .count();
        let release_deletes = st
            .deletes
            .iter()
            .filter(|p| p.contains("/releases/"))
            .count();
        if release_deletes > 0
            && let Some(ref outcome) = self.on_after_release_delete
        {
            return outcome.clone();
        }
        if release_lists >= 2 {
            return self.on_recheck.clone();
        }
        Ok(BTreeSet::new())
    }
}
