// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::exec_support::Ran;
use crate::native_checkout::{Rig, commit, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_repair::{object_path, overwrite};
use crate::native_setup_velnor_fetch::{Cold, RAN, default_branch_commit, upstream};

fn haves(rig: &Rig) -> usize {
    std::fs::read_to_string(rig.root.join("packets.txt"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("fetch> have "))
        .count()
}

#[test]
fn setup_only_mirror_negotiates_from_the_previous_tip() -> Result<()> {
    let rig = Rig::new()?;
    let pinned = default_branch_commit(&rig)?;
    let cold = Cold::new(&rig)?;
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in *\" fetch \"*) GIT_TRACE_PACKET='{}/packets.txt'; export GIT_TRACE_PACKET;; esac\n",
            rig.root.display()
        ),
    )?;
    let first = cold.run(&pinned)?;
    assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
    assert_eq!(haves(&rig), 0);
    let next = rig.advance("third")?;
    let second = cold.run_job(&cold.job_at(&pinned, &next)?)?;
    assert_eq!(second.code, Some(0), "{}\n{}", second.stdout, second.stderr);
    assert!(second.has_line(RAN), "{}", second.stdout);
    assert_eq!(rig.fetches(), 2);
    assert!(haves(&rig) > 0, "the second fetch sent no have line");
    assert_eq!(cold.mirror_refs()?, "");
    Ok(())
}

const TIP: &str = "velnor-negotiation-tip";

fn tip_path(rig: &Rig) -> std::path::PathBuf {
    rig.mirror().join(TIP)
}

fn fetch_starts(rig: &Rig) -> Vec<String> {
    std::fs::read_to_string(rig.trace())
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("\"event\":\"start\"") && line.contains("\"fetch\""))
        .map(str::to_owned)
        .collect()
}

fn negotiated(rig: &Rig) -> usize {
    fetch_starts(rig)
        .iter()
        .filter(|line| line.contains("--negotiation-tip="))
        .count()
}

fn warmed(rig: &Rig) -> Result<(Cold<'_>, String)> {
    let pinned = default_branch_commit(rig)?;
    let cold = Cold::new(rig)?;
    let first = cold.run(&pinned)?;
    assert_eq!(first.code, Some(0), "{}\n{}", first.stdout, first.stderr);
    Ok((cold, pinned))
}

fn second_job(rig: &Rig, cold: &Cold<'_>, pinned: &str, file: &str) -> Result<Ran> {
    let next = rig.advance(file)?;
    std::fs::remove_file(rig.trace()).ok();
    cold.run_job(&cold.job_at(pinned, &next)?)
}

fn succeeded(ran: &Ran) {
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert!(ran.has_line(RAN), "{}", ran.stdout);
}

fn recorded(rig: &Rig) -> Result<String> {
    Ok(std::fs::read_to_string(tip_path(rig))?.trim().to_owned())
}

#[test]
fn a_tip_that_lost_an_ancestor_does_not_fail_this_or_a_later_job() -> Result<()> {
    let rig = Rig::new()?;
    let (cold, pinned) = warmed(&rig)?;
    let tip = recorded(&rig)?;
    let parent = git(&rig.mirror(), &["rev-parse", &format!("{tip}^")])?;
    let object = rig
        .mirror()
        .join("objects")
        .join(&parent[..2])
        .join(&parent[2..]);
    assert!(object.exists(), "the parent is not a loose object");
    std::fs::remove_file(object)?;
    for file in ["third", "fourth"] {
        succeeded(&second_job(&rig, &cold, &pinned, file)?);
    }
    assert_eq!(
        recorded(&rig)?,
        git(&upstream(&rig), &["rev-parse", "main"])?
    );
    Ok(())
}

#[test]
fn the_tip_adds_candidates_to_the_refs_of_the_mirror() -> Result<()> {
    let rig = Rig::new()?;
    let (cold, pinned) = warmed(&rig)?;
    let work = rig.root.join("work");
    let remote = upstream(&rig).to_string_lossy().into_owned();
    git(&work, &["checkout", "-q", "feature"])?;
    for index in 0..10 {
        commit(&work, &format!("feature-{index}"))?;
    }
    git(&work, &["push", "-q", &remote, "feature"])?;
    git(&work, &["checkout", "-q", "main"])?;
    git(
        &rig.mirror(),
        &["fetch", "-q", &remote, "feature:refs/heads/feature"],
    )?;
    git(&work, &["merge", "-q", "--no-ff", "-m", "join", "feature"])?;
    git(&work, &["push", "-q", &remote, "main"])?;
    let joined = git(&work, &["rev-parse", "HEAD"])?;
    std::fs::write(rig.root.join("packed"), "")?;
    let before = stored(&rig)?;
    std::fs::remove_file(rig.trace()).ok();
    succeeded(&cold.run_job(&cold.job_at(&pinned, &joined)?)?);
    assert_eq!(negotiated(&rig), 1);
    let added = stored(&rig)? - before;
    assert!(
        added < 15,
        "the fetch stored {added} objects it already had"
    );
    Ok(())
}

fn stored(rig: &Rig) -> Result<usize> {
    let report = git(&rig.mirror(), &["count-objects", "-v"])?;
    Ok(report
        .lines()
        .filter_map(|line| line.split_once(": "))
        .filter(|(key, _)| matches!(*key, "count" | "in-pack"))
        .filter_map(|(_, value)| value.parse::<usize>().ok())
        .sum())
}

#[test]
fn a_garbage_tip_file_is_never_passed_to_git() -> Result<()> {
    let payloads: [&[u8]; 4] = [
        b"--upload-pack=touch PWNED\n",
        b"+refs/heads/*:refs/heads/*\n",
        &[0xff, 0xfe, 0, 1, 2],
        b"",
    ];
    for bytes in payloads {
        let rig = Rig::new()?;
        let (cold, pinned) = warmed(&rig)?;
        std::fs::write(tip_path(&rig), bytes)?;
        succeeded(&second_job(&rig, &cold, &pinned, "third")?);
        assert_eq!(negotiated(&rig), 0, "{bytes:?}");
    }
    Ok(())
}

#[test]
fn a_tip_commit_the_mirror_does_not_have_fetches_normally() -> Result<()> {
    let rig = Rig::new()?;
    let (cold, pinned) = warmed(&rig)?;
    std::fs::write(tip_path(&rig), format!("{}\n", "b".repeat(40)))?;
    succeeded(&second_job(&rig, &cold, &pinned, "third")?);
    assert_eq!(
        recorded(&rig)?,
        git(&upstream(&rig), &["rev-parse", "main"])?
    );
    Ok(())
}

#[test]
fn an_oversized_tip_file_is_read_only_up_to_its_cap() -> Result<()> {
    let rig = Rig::new()?;
    let (cold, pinned) = warmed(&rig)?;
    let tip = recorded(&rig)?;
    std::fs::write(tip_path(&rig), format!("{}{tip}\n", " ".repeat(200)))?;
    succeeded(&second_job(&rig, &cold, &pinned, "third")?);
    assert_eq!(negotiated(&rig), 0);
    Ok(())
}

#[test]
fn a_refetch_passes_no_tip() -> Result<()> {
    let rig = Rig::new()?;
    let (cold, pinned) = warmed(&rig)?;
    let blob = git(
        &rig.mirror(),
        &[
            "rev-parse",
            &format!("{pinned}:actions/setup-velnor/action.yml"),
        ],
    )?;
    overwrite(&object_path(&rig.mirror(), &blob), b"not a zlib stream")?;
    succeeded(&second_job(&rig, &cold, &pinned, "third")?);
    let starts = fetch_starts(&rig);
    let refetches: Vec<_> = starts
        .iter()
        .filter(|l| l.contains("\"--refetch\""))
        .collect();
    assert!(!refetches.is_empty(), "the mirror was not refetched");
    assert!(refetches.iter().all(|l| !l.contains("--negotiation-tip=")));
    assert!(negotiated(&rig) >= 1, "the incremental fetch sent no tip");
    Ok(())
}
