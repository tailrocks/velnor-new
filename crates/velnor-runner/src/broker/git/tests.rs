// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use url::Url;

use super::{fetch_env, git, output};

fn state(pid: &str) -> String {
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .expect("run ps");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn alive(pid: &str) -> bool {
    let stat = state(pid);
    !stat.is_empty() && !stat.starts_with('Z')
}

async fn became_a_zombie(pid: &str) -> bool {
    for _ in 0..40 {
        if state(pid).starts_with('Z') {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

async fn pid_from(file: &Path) -> String {
    for _ in 0..100 {
        if let Ok(text) = std::fs::read_to_string(file)
            && !text.trim().is_empty()
        {
            return text.trim().to_owned();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("git alias never wrote its pid");
}

#[tokio::test]
async fn dropping_a_running_git_on_a_current_thread_runtime_kills_its_group() {
    let dir = std::env::temp_dir().join(format!("velnor-git-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let file = dir.join("pid");
    let alias = format!("alias.s=!echo $$ > {}; exec sleep 30", file.display());
    let args = ["-c".to_owned(), alias, "s".to_owned()];
    let run = tokio::time::timeout(Duration::from_secs(2), git(&args, &[]));
    let (outcome, pid) = tokio::join!(run, pid_from(&file));
    let survived = alive(&pid);
    if survived {
        let _ = Command::new("kill").args(["-KILL", &pid]).status();
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(outcome.is_err(), "git should still have been running");
    assert!(
        !survived,
        "the git process group outlived the dropped future"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_holding_stderr_dies_when_the_leader_already_exited() {
    let dir = std::env::temp_dir().join(format!("velnor-git-member-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let file = dir.join("pid");
    let alias = format!("alias.s=!sleep 30 & echo $! > {}; exit 0", file.display());
    let args = ["-c".to_owned(), alias, "s".to_owned()];
    let run = tokio::time::timeout(Duration::from_secs(2), git(&args, &[]));
    let (outcome, pid) = tokio::join!(run, pid_from(&file));
    let survived = alive(&pid);
    if survived {
        let _ = Command::new("kill").args(["-KILL", &pid]).status();
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(outcome.is_err(), "the member holds stderr open");
    assert!(!survived, "the group member outlived the dropped future");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_leader_stays_a_zombie_until_the_group_kill_is_sent() {
    let dir = std::env::temp_dir().join(format!("velnor-git-zombie-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let (member_file, leader_file) = (dir.join("member"), dir.join("leader"));
    let alias = format!(
        "alias.s=!sleep 30 & echo $! > {}; echo $PPID > {}; exit 0",
        member_file.display(),
        leader_file.display()
    );
    let args = ["-c".to_owned(), alias, "s".to_owned()];
    let run = tokio::time::timeout(Duration::from_secs(3), git(&args, &[]));
    let observe = async {
        let leader = pid_from(&leader_file).await;
        let zombie = became_a_zombie(&leader).await;
        (leader, zombie)
    };
    let (outcome, member, (leader, zombie)) = tokio::join!(run, pid_from(&member_file), observe);
    let member_survived = alive(&member);
    if member_survived {
        let _ = Command::new("kill").args(["-KILL", &member]).status();
    }
    let leader_left = state(&leader);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(outcome.is_err(), "the member holds stderr open");
    assert!(zombie, "the exited leader was reaped before the group kill");
    assert!(
        !member_survived,
        "the group member outlived the dropped future"
    );
    assert_eq!(leader_left, "", "the leader was never reaped");
}

#[tokio::test]
async fn git_runs_in_the_c_locale_whatever_the_host_locale_is() {
    let alias = "alias.s=!echo \"[$LC_ALL][${LANG-}][${LANGUAGE-}]\"".to_owned();
    let args = ["-c".to_owned(), alias, "s".to_owned()];
    let out = output(&args, None).await.expect("run git");
    assert_eq!(out.stdout.trim(), "[C][][]");
}

fn setting(env: &[(std::ffi::OsString, std::ffi::OsString)], name: &str) -> Option<String> {
    env.iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.to_string_lossy().into_owned())
}

#[test]
fn a_token_fetch_over_https_never_follows_a_redirect() {
    let url = Url::parse("https://github.example.com").expect("url");
    let env = fetch_env(&url, Some("secret"));
    assert_eq!(setting(&env, "GIT_CONFIG_COUNT").as_deref(), Some("2"));
    assert_eq!(
        setting(&env, "GIT_CONFIG_KEY_1").as_deref(),
        Some("http.followRedirects")
    );
    assert_eq!(
        setting(&env, "GIT_CONFIG_VALUE_1").as_deref(),
        Some("false")
    );
}

#[test]
fn git_may_speak_only_https_and_the_scheme_of_the_admitted_server() {
    for (server, allowed) in [
        ("https://github.example.com", "https"),
        ("http://127.0.0.1:8080", "https:http"),
        ("file:///srv/git", "https:file"),
    ] {
        let env = fetch_env(&Url::parse(server).expect("url"), Some("secret"));
        assert_eq!(
            setting(&env, "GIT_ALLOW_PROTOCOL").as_deref(),
            Some(allowed),
            "{server}"
        );
    }
}
