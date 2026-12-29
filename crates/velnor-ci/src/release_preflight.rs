// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_release::SHARED_BOT_SLUGS;

use crate::error::CiError;
use crate::github::{
    ApiCompare, ApiRepo, GitHub, Repo, commit_pulls_path, compare_path, encode, parse,
    pull_commits_path, repo_path,
};

const PAGE: usize = 100;

#[derive(Debug, Deserialize)]
struct ApiPull {
    number: u64,
    merged_at: Option<String>,
    merge_commit_sha: Option<String>,
    user: Option<ApiUser>,
    head: ApiHead,
    base: ApiBase,
}

#[derive(Debug, Deserialize)]
struct ApiUser {
    id: u64,
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Deserialize)]
struct ApiHead {
    #[serde(rename = "ref")]
    branch: String,
    repo: Option<ApiRepository>,
}

#[derive(Debug, Deserialize)]
struct ApiBase {
    #[serde(rename = "ref")]
    branch: String,
    repo: Option<ApiRepository>,
}

#[derive(Debug, Deserialize)]
struct ApiRepository {
    id: u64,
    full_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiPrCommit {
    sha: String,
}

fn repository_label(repository: Option<&ApiRepository>, fallback: &str) -> String {
    repository
        .and_then(|repository| repository.full_name.as_deref())
        .map_or_else(
            || fallback.to_owned(),
            |name| name.escape_debug().to_string(),
        )
}

struct Binding<'a> {
    github: &'a dyn GitHub,
    repo: &'a Repo,
    repository: &'a ApiRepo,
    app: &'a str,
    expected_login: &'a str,
    bot: &'a ApiUser,
    verified: &'a str,
}

pub(crate) fn validate_app_slug(app: &str) -> Result<(), CiError> {
    if SHARED_BOT_SLUGS.contains(&app) {
        return Err(CiError::new(format!(
            "App slug {app:?} is a shared bot that any repository can act as; name the release App of the repository"
        )));
    }
    if !velnor_release::valid_app_slug(app) {
        return Err(CiError::new(format!(
            "App slug `{}` is not a lowercase GitHub App slug (lowercase letters and digits separated by single hyphens, at most 64 characters)",
            app.escape_debug()
        )));
    }
    Ok(())
}

fn validate_verified_and_app(verified: &str, app: &str) -> Result<(), CiError> {
    if verified.len() != 40
        || !verified
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(CiError::new(format!(
            "the verified commit `{}` is not a full lowercase commit SHA",
            verified.escape_debug()
        )));
    }
    validate_app_slug(app)
}

fn release_repository(github: &dyn GitHub, repo: &Repo) -> Result<ApiRepo, CiError> {
    let repository: ApiRepo = parse(&github.get(&repo_path(repo))?, "repository of the release")?;
    if repository.id == 0 || repository.default_branch.is_empty() {
        return Err(CiError::new(format!(
            "the GitHub API returned no id or default branch for {repo}, so the release pull request cannot be bound to this repository"
        )));
    }
    Ok(repository)
}

fn release_app_bot(
    github: &dyn GitHub,
    app: &str,
    expected_login: &str,
) -> Result<ApiUser, CiError> {
    let bot: ApiUser = parse(
        &github.get(&format!("/users/{}%5Bbot%5D", encode(app)))?,
        "App bot account",
    )?;
    if bot.id == 0 || bot.kind != "Bot" || bot.login != expected_login {
        return Err(CiError::new(format!(
            "the account for release App {app} is {} (account id {}, type {}), not the App bot account {expected_login}",
            bot.login.escape_debug(),
            bot.id,
            bot.kind.escape_debug()
        )));
    }
    Ok(bot)
}

fn validate_pull_identity(binding: &Binding<'_>, pull: &ApiPull) -> Result<(), CiError> {
    if pull.head.repo.as_ref().map(|repository| repository.id) != Some(binding.repository.id) {
        let source = repository_label(
            pull.head.repo.as_ref(),
            "a repository the GitHub API did not name",
        );
        return Err(CiError::new(format!(
            "release pull request #{} comes from {source}, not from this repository {}; release pull requests must come from a branch of this repository, not a fork",
            pull.number, binding.repo
        )));
    }
    if pull.base.repo.as_ref().map(|repository| repository.id) != Some(binding.repository.id) {
        let target = repository_label(
            pull.base.repo.as_ref(),
            "a repository the GitHub API did not name",
        );
        return Err(CiError::new(format!(
            "release pull request #{} targets {target}, not this repository {}",
            pull.number, binding.repo
        )));
    }
    if pull.base.branch != binding.repository.default_branch {
        return Err(CiError::new(format!(
            "release pull request #{} targets branch {}, not the default branch {}",
            pull.number,
            pull.base.branch.escape_debug(),
            binding.repository.default_branch.escape_debug()
        )));
    }
    let Some(author) = &pull.user else {
        return Err(CiError::new(format!(
            "release pull request #{} names no author, so it is not bound to the {} App bot account {} (account id {})",
            pull.number, binding.app, binding.expected_login, binding.bot.id
        )));
    };
    if author.id != binding.bot.id {
        return Err(CiError::new(format!(
            "release pull request #{} was opened by {} (account id {}), not by the {} App bot account {} (account id {})",
            pull.number,
            author.login.escape_debug(),
            author.id,
            binding.app,
            binding.expected_login,
            binding.bot.id
        )));
    }
    if pull.merged_at.as_deref().is_none_or(str::is_empty) {
        return Err(CiError::new(format!(
            "release pull request #{} is not merged",
            pull.number
        )));
    }
    if pull.merge_commit_sha.as_deref() != Some(binding.verified) {
        let merged_as = pull.merge_commit_sha.as_deref().map_or_else(
            || "no merge commit".to_owned(),
            |sha| sha.escape_debug().to_string(),
        );
        return Err(CiError::new(format!(
            "release pull request #{} was merged as {merged_as}, not as the verified commit {}",
            pull.number, binding.verified
        )));
    }
    Ok(())
}

fn validate_pull_commits(binding: &Binding<'_>, pull: &ApiPull) -> Result<(), CiError> {
    let commits: Vec<ApiPrCommit> = parse(
        &binding
            .github
            .get(&pull_commits_path(binding.repo, pull.number))?,
        "commits of the pull request",
    )?;
    let Some(chosen) = commits.last() else {
        return Err(CiError::new(format!(
            "release pull request #{} has no commits, so cannot tell which commit release-plz would tag",
            pull.number
        )));
    };
    if chosen.sha == binding.verified {
        return Ok(());
    }
    let compare: ApiCompare = parse(
        &binding
            .github
            .get(&compare_path(binding.repo, &chosen.sha, binding.verified))?,
        "comparison",
    )?;
    match compare.status.as_str() {
        "ahead" => Err(CiError::new(format!(
            "release pull request #{} has its last commit {} inside the verified commit {}, so release-plz would tag that commit and not the verified one; release PRs must be squash-merged (or merged through a merge queue with squash) so the tag names the verified commit",
            pull.number,
            chosen.sha.escape_debug(),
            binding.verified
        ))),
        "behind" | "diverged" | "identical" => Ok(()),
        status => Err(CiError::new(format!(
            "release pull request #{} has an unknown comparison status {}",
            pull.number,
            status.escape_debug()
        ))),
    }
}

pub fn check_release_source(
    github: &dyn GitHub,
    repo: &Repo,
    verified: &str,
    prefixes: &[String],
    app: &str,
) -> Result<(), CiError> {
    validate_verified_and_app(verified, app)?;
    let pulls: Vec<ApiPull> = parse(
        &github.get(&commit_pulls_path(repo, verified))?,
        "pull requests of the commit",
    )?;
    if pulls.len() >= PAGE {
        return Err(CiError::new(format!(
            "{PAGE} or more pull requests are associated with {verified}; cannot tell which release pull request release-plz would tag"
        )));
    }
    let matching: Vec<&ApiPull> = pulls
        .iter()
        .filter(|pull| {
            prefixes
                .iter()
                .any(|prefix| pull.head.branch.starts_with(prefix.as_str()))
        })
        .collect();
    if matching.is_empty() {
        return Ok(());
    }
    let repository = release_repository(github, repo)?;
    let expected_login = format!("{app}[bot]");
    let bot = release_app_bot(github, app, &expected_login)?;
    let binding = Binding {
        github,
        repo,
        repository: &repository,
        app,
        expected_login: &expected_login,
        bot: &bot,
        verified,
    };
    for pull in matching {
        validate_pull_identity(&binding, pull)?;
        validate_pull_commits(&binding, pull)?;
    }
    Ok(())
}
