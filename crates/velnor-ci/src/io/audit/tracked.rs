// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use velnor_model::RepoPath;

use crate::error::CiError;

const CHUNK: usize = 256;
const REGULAR_MODES: [&str; 2] = ["100644", "100755"];

pub(super) fn refuse_replaced(
    root: &Path,
    dep_info: &Path,
    paths: &[RepoPath],
) -> Result<(), CiError> {
    for chunk in paths.chunks(CHUNK) {
        if let Some(path) = first_replaced(root, chunk)? {
            return Err(CiError::new(format!(
                "{} names {}, a tracked file whose bytes differ from the git index after the build; a build script replaced it with content the repository does not track: stop the build script from writing a tracked path, or track the content",
                dep_info.display(),
                path.as_str()
            )));
        }
    }
    Ok(())
}

fn first_replaced(root: &Path, paths: &[RepoPath]) -> Result<Option<RepoPath>, CiError> {
    let staged = git(root, &["ls-files", "-s", "-z"], paths)?;
    let entries: Vec<(RepoPath, String)> = String::from_utf8_lossy(&staged)
        .split('\0')
        .filter_map(staged_regular)
        .filter(|(path, _)| root.join(path.as_str()).is_file())
        .collect();
    if entries.is_empty() {
        return Ok(None);
    }
    let names: Vec<RepoPath> = entries.iter().map(|(path, _)| path.clone()).collect();
    let hashed = git(root, &["hash-object", "--no-filters"], &names)?;
    let hashed = String::from_utf8_lossy(&hashed);
    let found: Vec<&str> = hashed.lines().collect();
    if found.len() != entries.len() {
        return Err(CiError::new(format!(
            "git hash-object printed {} ids for {} tracked files",
            found.len(),
            entries.len()
        )));
    }
    Ok(entries
        .into_iter()
        .zip(found)
        .find(|((_, staged), now)| staged != now)
        .map(|((path, _), _)| path))
}

fn staged_regular(entry: &str) -> Option<(RepoPath, String)> {
    let (meta, name) = entry.split_once('\t')?;
    let mut fields = meta.split(' ');
    let (mode, id, stage) = (fields.next()?, fields.next()?, fields.next()?);
    (stage == "0" && REGULAR_MODES.contains(&mode))
        .then(|| RepoPath::new(name).ok().map(|path| (path, id.to_owned())))
        .flatten()
}

fn git(root: &Path, args: &[&str], paths: &[RepoPath]) -> Result<Vec<u8>, CiError> {
    let output = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(root)
        .args(args)
        .arg("--")
        .args(paths.iter().map(RepoPath::as_str))
        .output()
        .map_err(|error| CiError::new(format!("cannot run git: {error}")))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(CiError::new(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}
