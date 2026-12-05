// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{RepositoryReply, public_fixture_config, removed_bindings, removed_fixture};
use crate::config::RepositoryConnection;
use crate::scale_set::{EnsureError, removed_binding_identity};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn restored_public_connection() -> TestResult<(tempfile::TempDir, RepositoryConnection)> {
    let config = public_fixture_config("conn-test-1")?;
    let public = config.connections().first().ok_or("connection")?;
    assert!(!public.repository_visibility.is_private());
    let dir = tempfile::tempdir()?;
    removed_fixture(dir.path(), public);
    let restored = removed_bindings(dir.path(), &config.without_connections())?
        .pop()
        .ok_or("restored binding")?;
    Ok((dir, restored))
}

#[test]
fn a_removed_connection_passes_the_removal_lookup_whatever_the_live_visibility() -> TestResult {
    let (_dir, restored) = restored_public_connection()?;
    for private in [false, true] {
        let mut github = RepositoryReply::repository(42, private);
        let identity = removed_binding_identity(&mut github, &restored, "pat")?;
        assert_eq!(identity.is_private(), private);
        assert!(restored.matches_scope(&identity));
    }
    Ok(())
}

#[test]
fn the_removal_lookup_still_refuses_another_repository() -> TestResult {
    let (_dir, restored) = restored_public_connection()?;
    let other = |id: i64, owner: &str, name: &str, full_name: &str| {
        RepositoryReply::json(format!(
            r#"{{"id":{id},"name":"{name}","full_name":"{full_name}","owner":{{"login":"{owner}"}},"private":false}}"#
        ))
    };
    for mut github in [
        other(43, "owner", "repo", "owner/repo"),
        other(42, "elsewhere", "repo", "elsewhere/repo"),
        other(42, "owner", "other", "owner/other"),
        other(42, "owner", "repo", "owner/other"),
    ] {
        assert_eq!(
            removed_binding_identity(&mut github, &restored, "pat"),
            Err(EnsureError::Rejected)
        );
    }
    Ok(())
}

#[test]
fn a_failed_removal_lookup_is_never_ok() -> TestResult {
    let (_dir, restored) = restored_public_connection()?;
    let mut github = RepositoryReply::status(500);
    assert!(removed_binding_identity(&mut github, &restored, "pat").is_err());
    Ok(())
}
