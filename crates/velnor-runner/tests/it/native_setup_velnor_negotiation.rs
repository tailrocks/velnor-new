// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::native_checkout::Rig;
use crate::native_checkout_env::wrapper_env;
use crate::native_setup_velnor_fetch::{Cold, RAN, default_branch_commit};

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
