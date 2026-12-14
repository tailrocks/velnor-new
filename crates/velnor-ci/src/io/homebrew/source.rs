// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use velnor_release::SourceRepo;

use crate::error::CiError;
use crate::github::{ApiRepo, GitHub, Repo, encode, release_by_tag_path};
use crate::homebrew::{ApiRelease, TapSource};
use crate::io::http::HttpGitHub;
use crate::io::read_limited;
use crate::release::PlainName;
use crate::release_commit::tagged_commit;

const MAX_PAGES: u32 = 30;

pub(super) struct GitHubTapSource {
    github: HttpGitHub,
}

#[derive(Deserialize)]
struct FileObject {
    #[serde(rename = "type")]
    kind: String,
    encoding: Option<String>,
    content: Option<String>,
}

impl GitHubTapSource {
    pub(super) fn new(github: HttpGitHub) -> Self {
        Self { github }
    }
}

fn repo(source: &SourceRepo) -> Result<Repo, CiError> {
    Repo::parse(&source.to_string())
}

impl TapSource for GitHubTapSource {
    fn releases(&self, source: &SourceRepo) -> Result<Vec<ApiRelease>, CiError> {
        let mut releases = Vec::new();
        for page in 1..=MAX_PAGES {
            let path = format!("/repos/{source}/releases?per_page=100&page={page}");
            let (body, next) = self.github.get_page(&path)?;
            let mut batch: Vec<ApiRelease> = serde_json::from_str(&body)
                .map_err(|e| CiError::new(format!("GET {path} is not a release list: {e}")))?;
            releases.append(&mut batch);
            if !next {
                return Ok(releases);
            }
        }
        Err(CiError::new(format!(
            "{source} lists more than {} releases, so the newest release cannot be found",
            MAX_PAGES * 100
        )))
    }

    fn release(&self, source: &SourceRepo, tag: &str) -> Result<ApiRelease, CiError> {
        let path = release_by_tag_path(&repo(source)?, tag);
        serde_json::from_str(&self.github.get(&path)?)
            .map_err(|e| CiError::new(format!("GET {path} is not a release: {e}")))
    }

    fn default_branch(&self, source: &SourceRepo) -> Result<String, CiError> {
        let path = format!("/repos/{source}");
        let body = self.github.get(&path)?;
        let api_repo: ApiRepo = serde_json::from_str(&body)
            .map_err(|e| CiError::new(format!("GET {path} is not a repository: {e}")))?;
        if api_repo.default_branch.is_empty() {
            return Err(CiError::new(format!(
                "GET {path} returned an empty default_branch"
            )));
        }
        Ok(api_repo.default_branch)
    }

    fn tag_commit(&self, source: &SourceRepo, tag: &str) -> Result<String, CiError> {
        tagged_commit(&self.github, &repo(source)?, &PlainName::tag(tag)?)
    }

    fn asset(&self, source: &SourceRepo, id: u64, limit: u64) -> Result<Vec<u8>, CiError> {
        let reader = self
            .github
            .open_asset(&format!("/repos/{source}/releases/assets/{id}"))?;
        read_limited(reader, limit)
    }

    fn file_at(
        &self,
        source: &SourceRepo,
        path: &str,
        commit: &str,
    ) -> Result<Option<String>, CiError> {
        let encoded = path.split('/').map(encode).collect::<Vec<_>>().join("/");
        let request = format!("/repos/{source}/contents/{encoded}?ref={commit}");
        let body = match self.github.get(&request) {
            Ok(body) => body,
            Err(error) if error.is_missing() => return Ok(None),
            Err(error) => return Err(error),
        };
        let file: FileObject = serde_json::from_str(&body)
            .map_err(|e| CiError::new(format!("GET {request} is not a file: {e}")))?;
        let ("file", Some("base64"), Some(wrapped)) =
            (file.kind.as_str(), file.encoding.as_deref(), file.content)
        else {
            return Err(CiError::new(format!("GET {request} is not a base64 file")));
        };
        let compact: String = wrapped
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n'))
            .collect();
        let bytes = STANDARD
            .decode(compact)
            .map_err(|e| CiError::new(format!("GET {request}: content is not base64: {e}")))?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| CiError::new(format!("GET {request}: content is not UTF-8")))
    }
}
