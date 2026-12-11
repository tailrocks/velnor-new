// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::Mutex;

use velnor_ci::error::CiError;
use velnor_ci::github::{GitHub, Repo};
use velnor_ci::release_family::{
    Family, GitHubPost, family_tag, lines, require_pushed, tag_of, version_of,
};

const VERIFIED: &str = "1111111111111111111111111111111111111111";
const EARLIER: &str = "2222222222222222222222222222222222222222";

#[derive(Default)]
struct Fake {
    tag_on: Mutex<Option<String>>,
    published: bool,
    draft: Mutex<bool>,
    posts: Mutex<Vec<String>>,
}

impl GitHub for Fake {
    fn get(&self, path: &str) -> Result<String, CiError> {
        let tag_on = self
            .tag_on
            .lock()
            .map_err(|e| CiError::new(e.to_string()))?
            .clone();
        let draft = *self.draft.lock().map_err(|e| CiError::new(e.to_string()))?;
        Ok(if path.contains("/releases?") {
            let mut releases = Vec::new();
            if self.published {
                releases.push(r#"{"tag_name":"v0.1.80","draft":false}"#);
            }
            if draft {
                releases.push(r#"{"tag_name":"v0.1.80","draft":true}"#);
            }
            format!("[{}]", releases.join(","))
        } else if path.contains("matching-refs") {
            match tag_on {
                Some(_) => r#"[{"ref":"refs/tags/v0.1.80"}]"#.to_owned(),
                None => "[]".to_owned(),
            }
        } else if path.contains("/git/ref/tags/") {
            format!(
                r#"{{"object":{{"type":"commit","sha":"{}"}}}}"#,
                tag_on.ok_or_else(|| CiError::new("no tag"))?
            )
        } else if path.contains("/compare/") {
            r#"{"status":"ahead"}"#.to_owned()
        } else {
            return Err(CiError::new(format!("unexpected {path}")));
        })
    }
}

impl GitHubPost for Fake {
    fn post(&self, path: &str, json: &str) -> Result<String, CiError> {
        if path.ends_with("/git/refs") {
            *self
                .tag_on
                .lock()
                .map_err(|e| CiError::new(e.to_string()))? = Some(VERIFIED.to_owned());
        } else {
            *self.draft.lock().map_err(|e| CiError::new(e.to_string()))? = true;
        }
        self.posts
            .lock()
            .map_err(|e| CiError::new(e.to_string()))?
            .push(json.to_owned());
        Ok("{}".to_owned())
    }
}

fn run(fake: &Fake) -> Result<Family, CiError> {
    let tag = tag_of("v{{ version }}", "0.1.80")?;
    family_tag(fake, &Repo::parse("tailrocks/velnor-new")?, VERIFIED, &tag)
}

#[test]
fn a_new_family_tag_is_created_on_the_verified_commit_with_one_draft_release() -> Result<(), CiError>
{
    let fake = Fake::default();
    assert_eq!(
        lines(&run(&fake)?),
        format!("tag=v0.1.80\ncommit={VERIFIED}\nbuild=true\n")
    );
    assert_eq!(
        fake.posts
            .lock()
            .map_err(|e| CiError::new(e.to_string()))?
            .len(),
        2
    );
    Ok(())
}

#[test]
fn the_family_tag_command_refuses_a_mismatched_pushed_tag_before_any_request() {
    use std::net::TcpListener;
    use std::process::Command;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    listener
        .set_nonblocking(true)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let dir = std::env::temp_dir().join(format!("velnor-ci-family-tag-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| unreachable!("{e}"));
    let metadata = dir.join("metadata.json");
    std::fs::write(
        &metadata,
        r#"{"packages":[{"name":"app","version":"0.1.80"}]}"#,
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["release", "family-tag", "--repo", "tailrocks/velnor-new"])
        .args([
            "--verified-commit",
            VERIFIED,
            "--tag-pattern",
            "v{{ version }}",
        ])
        .args(["--pushed-tag", "v0.1.79", "--package", "app"])
        .arg(&metadata)
        .env("GITHUB_API_URL", format!("http://{address}"))
        .env("GITHUB_TOKEN", "not-a-token")
        .env_remove("GITHUB_OUTPUT")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let _ignored = std::fs::remove_dir_all(&dir);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(
            "the pushed tag v0.1.79 is not the family tag v0.1.80 of the package versions"
        ),
        "{output:?}"
    );
    assert!(
        listener.accept().is_err(),
        "the command reached the GitHub API before it refused the pushed tag"
    );
}

#[test]
fn a_family_tag_on_another_commit_fails_closed_with_both_commits_in_the_error() {
    let fake = Fake {
        tag_on: Mutex::new(Some(EARLIER.to_owned())),
        ..Fake::default()
    };
    let error = run(&fake).expect_err("a tag on another commit must be refused");
    assert_eq!(
        error.to_string(),
        format!("tag v0.1.80 is on {EARLIER}, not on the verified commit {VERIFIED}")
    );
    assert!(fake.posts.lock().is_ok_and(|posts| posts.is_empty()));
}

#[test]
fn a_family_tag_rerun_on_the_same_commit_reuses_the_tag_and_draft() -> Result<(), CiError> {
    let fake = Fake {
        tag_on: Mutex::new(Some(VERIFIED.to_owned())),
        draft: Mutex::new(true),
        ..Fake::default()
    };
    assert_eq!(
        lines(&run(&fake)?),
        format!("tag=v0.1.80\ncommit={VERIFIED}\nbuild=true\n")
    );
    assert!(fake.posts.lock().is_ok_and(|posts| posts.is_empty()));
    Ok(())
}

#[test]
fn a_published_family_release_on_an_earlier_ancestor_is_no_release() -> Result<(), CiError> {
    let fake = Fake {
        tag_on: Mutex::new(Some(EARLIER.to_owned())),
        published: true,
        ..Fake::default()
    };
    assert_eq!(lines(&run(&fake)?), "tag=v0.1.80\nbuild=false\n");
    assert!(fake.posts.lock().is_ok_and(|posts| posts.is_empty()));
    Ok(())
}

#[test]
fn the_binaries_must_share_one_version() {
    let metadata =
        |version: &str| format!(r#"{{"packages":[{{"name":"app","version":"{version}"}}]}}"#);
    let both = vec![
        metadata("0.1.80"),
        metadata("0.1.80").replace("app", "tools"),
    ];
    let names = vec!["app".to_owned(), "tools".to_owned()];
    assert_eq!(version_of(&both, &names).ok().as_deref(), Some("0.1.80"));
    let split = vec![
        metadata("0.1.80"),
        metadata("0.1.81").replace("app", "tools"),
    ];
    assert!(version_of(&split, &names).is_err());
}

#[test]
fn a_prerelease_member_version_is_refused_for_a_stable_family_tag() {
    let metadata = |version: &str| {
        format!(r#"{{"packages":[{{"name":"velnor-gen","version":"{version}"}}]}}"#)
    };
    let packages = vec!["velnor-gen".to_owned()];
    assert!(matches!(
        version_of(&[metadata("0.1.124-rc.1")], &packages),
        Err(error)
            if error.to_string().contains("package velnor-gen")
                && error.to_string().contains("0.1.124-rc.1")
    ));
}

#[test]
fn a_build_metadata_member_version_is_refused_for_a_stable_family_tag() {
    let metadata =
        |version: &str| format!(r#"{{"packages":[{{"name":"velnor-ci","version":"{version}"}}]}}"#);
    let packages = vec!["velnor-ci".to_owned()];
    assert!(matches!(
        version_of(&[metadata("0.1.124+build.1")], &packages),
        Err(error)
            if error.to_string().contains("package velnor-ci")
                && error.to_string().contains("0.1.124+build.1")
    ));
}

#[test]
fn an_exact_stable_member_version_is_accepted() {
    let metadata =
        |name: &str| format!(r#"{{"packages":[{{"name":"{name}","version":"0.1.124"}}]}}"#);
    let packages = vec!["velnor-gen".to_owned(), "velnor-ci".to_owned()];
    let input = [metadata("velnor-gen"), metadata("velnor-ci")];
    assert_eq!(
        version_of(&input, &packages).ok().as_deref(),
        Some("0.1.124")
    );
}

#[test]
fn a_pushed_tag_must_be_the_family_tag_of_the_versions() -> Result<(), CiError> {
    let tag = tag_of("tools-v{{ version }}", "0.1.97")?;
    assert!(require_pushed(&tag, "tools-v0.1.97").is_ok());
    for pushed in ["tools-v0.1.96", "tools-v0.1.97-rc1", "app-v0.1.97", ""] {
        assert!(require_pushed(&tag, pushed).is_err(), "{pushed}");
    }
    Ok(())
}
