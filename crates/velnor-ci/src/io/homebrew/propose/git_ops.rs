// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HOMEBREW_CHECK_WORKFLOW_PATH, HOMEBREW_CONFIG_PATH, HOMEBREW_WORKFLOW_PATH};
use velnor_release::homebrew::{Decision, Existing, MAX_FORMULA_BYTES};
use velnor_release::{HomebrewConfig, parse_config};

use super::super::CONFIG_LIMIT;
use super::context::{ProposeContext, TempIndex};
use crate::error::CiError;
use crate::homebrew_propose::{
    BotIdentity, CandidateFile, CommitMeta, FormulaBranch, check_ordering, validate_proposal_commit,
};

pub(super) fn tree_entry(
    ctx: &ProposeContext,
    rev: &str,
    path: &str,
) -> Result<Option<(String, String)>, CiError> {
    let out = ctx.git(&["ls-tree", "-z", rev, "--", path], None, false, None, None)?;
    if out.is_empty() {
        return Ok(None);
    }
    let line = std::str::from_utf8(&out)
        .map_err(|_| CiError::new(format!("non-UTF-8 ls-tree output for {path}")))?;
    let (meta, _) = line
        .trim_end_matches('\0')
        .split_once('\t')
        .ok_or_else(|| CiError::new(format!("malformed ls-tree entry for {path}")))?;
    let mut parts = meta.split_whitespace();
    let mode = parts
        .next()
        .ok_or_else(|| CiError::new(format!("malformed ls-tree mode for {path}")))?;
    let _kind = parts
        .next()
        .ok_or_else(|| CiError::new(format!("malformed ls-tree kind for {path}")))?;
    let sha = parts
        .next()
        .ok_or_else(|| CiError::new(format!("malformed ls-tree oid for {path}")))?;
    Ok(Some((mode.to_owned(), sha.to_owned())))
}

pub(super) fn show_blob_limited(
    ctx: &ProposeContext,
    rev: &str,
    path: &str,
    limit: u64,
) -> Result<Option<Vec<u8>>, CiError> {
    let Some((mode, _)) = tree_entry(ctx, rev, path)? else {
        return Ok(None);
    };
    if mode != "100644" && mode != "100755" {
        return Err(CiError::new(format!(
            "{path} at {rev} has unsupported Git mode {mode}"
        )));
    }
    let object = format!("{rev}:{path}");
    let size_bytes = ctx.git(&["cat-file", "-s", &object], None, false, None, None)?;
    let size: u64 = String::from_utf8_lossy(&size_bytes)
        .trim()
        .parse()
        .map_err(|_| CiError::new(format!("git printed no size for {object}")))?;
    if size > limit {
        return Err(CiError::new(format!(
            "{path} at {rev} is larger than {limit} bytes"
        )));
    }
    ctx.git(&["show", &object], None, false, None, None)
        .map(Some)
}

pub(super) fn read_tracked_config(
    ctx: &ProposeContext,
    head_sha: &str,
) -> Result<HomebrewConfig, CiError> {
    let config_binding = HOMEBREW_CONFIG_PATH;
    let config_path = config_binding.as_str();
    let bytes = show_blob_limited(ctx, head_sha, config_path, CONFIG_LIMIT)?
        .ok_or_else(|| CiError::new(format!("{config_path} does not exist at {head_sha}")))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| CiError::new(format!("{config_path} at {head_sha} is not UTF-8")))?;
    parse_config(&text).map_err(|error| CiError::new(error.to_string()))
}

pub(super) fn is_ancestor(
    ctx: &ProposeContext,
    ancestor: &str,
    descendant: &str,
) -> Result<bool, CiError> {
    let (status, _, stderr) = ctx.git_output(
        &["merge-base", "--is-ancestor", ancestor, descendant],
        None,
        false,
        None,
        None,
    )?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => {
            let detail = ctx.redact(String::from_utf8_lossy(&stderr).trim());
            Err(CiError::new(format!("git merge-base failed: {detail}")))
        }
    }
}

pub(super) fn check_snapshot_stability(
    ctx: &ProposeContext,
    head_sha: &str,
    tip_sha: &str,
) -> Result<(), CiError> {
    let config_path = HOMEBREW_CONFIG_PATH;
    let workflow_path = HOMEBREW_WORKFLOW_PATH;
    let check_path = HOMEBREW_CHECK_WORKFLOW_PATH;
    for path in [
        config_path.as_str(),
        workflow_path.as_str(),
        check_path.as_str(),
    ] {
        if tree_entry(ctx, head_sha, path)? != tree_entry(ctx, tip_sha, path)? {
            return Err(CiError::new(
                "tap config or workflow changed; start a new update",
            ));
        }
    }
    Ok(())
}

pub(super) fn ls_remote_ref(
    ctx: &ProposeContext,
    full_ref: &str,
) -> Result<Option<String>, CiError> {
    let out = ctx.git(
        &["ls-remote", &ctx.remote, full_ref],
        None,
        true,
        None,
        None,
    )?;
    let text = std::str::from_utf8(&out).map_err(|_| CiError::new("non-UTF-8 ls-remote output"))?;
    let mut lines = text.lines().filter(|line| !line.is_empty());
    let Some(first) = lines.next() else {
        return Ok(None);
    };
    if lines.next().is_some() {
        return Err(CiError::new(format!(
            "ls-remote returned multiple entries for {full_ref}"
        )));
    }
    let (sha, ref_name) = first
        .split_once('\t')
        .ok_or_else(|| CiError::new("malformed ls-remote line"))?;
    if ref_name != full_ref || sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CiError::new(format!(
            "malformed ls-remote entry for {full_ref}"
        )));
    }
    Ok(Some(sha.to_owned()))
}

pub(super) fn validate_remote_branch_commit(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    remote_sha: &str,
    tip_sha: &str,
    bot: &BotIdentity,
) -> Result<(Existing, String), CiError> {
    let parents_raw = ctx.git(
        &["rev-list", "--parents", "-n", "1", remote_sha],
        None,
        false,
        None,
        None,
    )?;
    let parents_line = std::str::from_utf8(&parents_raw)
        .map_err(|_| CiError::new("non-UTF-8 rev-list output"))?
        .trim();
    let tokens: Vec<&str> = parents_line.split_whitespace().collect();
    if tokens.len() != 2 || tokens[0] != remote_sha {
        return Err(CiError::new(format!(
            "velnor/formula/{} must have one parent",
            candidate.formula.name
        )));
    }
    let parent_sha = tokens[1];
    if !is_ancestor(ctx, parent_sha, tip_sha)? {
        return Err(CiError::new(format!(
            "velnor/formula/{} parent is not on the default branch",
            candidate.formula.name
        )));
    }
    let diff_raw = ctx.git(
        &[
            "diff-tree",
            "-r",
            "--no-renames",
            "--no-commit-id",
            "-z",
            parent_sha,
            remote_sha,
        ],
        None,
        false,
        None,
        None,
    )?;
    let meta_raw = ctx.git(
        &[
            "show",
            "-s",
            "--format=%an%x00%ae%x00%cn%x00%ce%x00%B",
            remote_sha,
        ],
        None,
        false,
        None,
        None,
    )?;
    let meta_text =
        std::str::from_utf8(&meta_raw).map_err(|_| CiError::new("non-UTF-8 commit metadata"))?;
    let meta_parts: Vec<&str> = meta_text.splitn(5, '\0').collect();
    if meta_parts.len() != 5 {
        return Err(CiError::new("malformed commit metadata"));
    }
    let formula_bytes =
        show_blob_limited(ctx, remote_sha, &candidate.path, MAX_FORMULA_BYTES as u64)?.ok_or_else(
            || {
                CiError::new(format!(
                    "velnor/formula/{} does not contain {}",
                    candidate.formula.name, candidate.path
                ))
            },
        )?;
    let commit_meta = CommitMeta {
        author_name: meta_parts[0],
        author_email: meta_parts[1],
        committer_name: meta_parts[2],
        committer_email: meta_parts[3],
        message: meta_parts[4],
    };
    let (existing, _) = validate_proposal_commit(
        candidate.formula,
        &diff_raw,
        &commit_meta,
        &formula_bytes,
        bot,
    )?;
    Ok((existing, parent_sha.to_owned()))
}

pub(super) fn check_tip_candidate(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    head_sha: &str,
    tip_sha: &str,
) -> Result<bool, CiError> {
    let name = &candidate.formula.name;
    let blob_raw = ctx.git(
        &["hash-object", "--stdin"],
        None,
        false,
        Some(&candidate.bytes),
        None,
    )?;
    let blob_sha = std::str::from_utf8(&blob_raw)
        .map_err(|_| CiError::new("non-UTF-8 hash-object output"))?
        .trim()
        .to_owned();
    let tip_entry = tree_entry(ctx, tip_sha, &candidate.path)?;
    if tip_entry
        .as_ref()
        .is_some_and(|(mode, oid)| mode == "100644" && oid == &blob_sha)
    {
        return Ok(false);
    }
    if tree_entry(ctx, head_sha, &candidate.path)? != tip_entry {
        return Err(CiError::new(format!(
            "tap formula {name} changed since the update; start a new update"
        )));
    }
    let tip_existing =
        match show_blob_limited(ctx, tip_sha, &candidate.path, MAX_FORMULA_BYTES as u64)? {
            None => Existing::Absent,
            Some(bytes) => {
                let text = String::from_utf8(bytes).map_err(|_| {
                    CiError::new(format!("{} at {tip_sha} is not UTF-8", candidate.path))
                })?;
                Existing::classify(&text, candidate.formula)
                    .map_err(|error| CiError::new(error.to_string()))?
            }
        };
    Ok(check_ordering(
        &tip_existing,
        &candidate.text,
        candidate.formula,
        &candidate.identity.version,
    )? == Decision::Write)
}

fn build_proposal_commit(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    tip_sha: &str,
    bot: &BotIdentity,
) -> Result<String, CiError> {
    let blob_raw = ctx.git(
        &["hash-object", "-w", "--stdin"],
        None,
        false,
        Some(&candidate.bytes),
        None,
    )?;
    let blob_sha = std::str::from_utf8(&blob_raw)
        .map_err(|_| CiError::new("non-UTF-8 hash-object output"))?
        .trim()
        .to_owned();
    let index = TempIndex::create()?;
    ctx.git(
        &["read-tree", tip_sha],
        None,
        false,
        None,
        Some(&index.path),
    )?;
    let cacheinfo = format!("100644,{blob_sha},{}", candidate.path);
    ctx.git(
        &["update-index", "--add", "--cacheinfo", &cacheinfo],
        None,
        false,
        None,
        Some(&index.path),
    )?;
    let tree_raw = ctx.git(&["write-tree"], None, false, None, Some(&index.path))?;
    let tree_sha = std::str::from_utf8(&tree_raw)
        .map_err(|_| CiError::new("non-UTF-8 write-tree output"))?
        .trim()
        .to_owned();
    let message = bot.commit_message(&candidate.formula.name, &candidate.identity.version);
    let commit_raw = ctx.git(
        &["commit-tree", &tree_sha, "-p", tip_sha],
        Some(bot),
        false,
        Some(message.as_bytes()),
        None,
    )?;
    Ok(std::str::from_utf8(&commit_raw)
        .map_err(|_| CiError::new("non-UTF-8 commit-tree output"))?
        .trim()
        .to_owned())
}

pub(super) fn push_proposal_branch(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    verified_ref: &FormulaBranch,
    expected_lease: &str,
    tip_sha: &str,
    bot: &BotIdentity,
) -> Result<String, CiError> {
    let name = &candidate.formula.name;
    let commit_sha = build_proposal_commit(ctx, candidate, tip_sha, bot)?;
    let _ = validate_remote_branch_commit(ctx, candidate, &commit_sha, tip_sha, bot)?;
    let lease_arg = format!(
        "--force-with-lease={}:{expected_lease}",
        verified_ref.as_ref_name()
    );
    let refspec = format!("{commit_sha}:{}", verified_ref.as_ref_name());
    if let Err(error) = ctx.git(
        &[
            "push",
            "--no-follow-tags",
            "--recurse-submodules=no",
            &lease_arg,
            &ctx.remote,
            &refspec,
        ],
        Some(bot),
        true,
        None,
        None,
    ) {
        let text = error.to_string();
        if text.contains("stale info")
            || text.contains("rejected")
            || text.contains("failed to push")
        {
            return Err(CiError::new(format!(
                "velnor/formula/{name} moved while it was proposed"
            )));
        }
        return Err(error);
    }
    Ok(commit_sha)
}
