# Velnor Speed M1: handoff, 2026-11-30

_Written by the goal manager, an agent session (Claude Code, Opus 5.5)._

This branch exists only to carry the handoff. Do not merge it. Every path under `handoff/` is a working record, not repository documentation.

## 1. Goal and plan

### The request

The owner asked for the initiative https://github.com/tailrocks/velnor-new/issues/2876 to be implemented fully autonomously, with the `taskrock:taskrock-goal` skill. Its aim is the lowest PR-to-main time, dogfooded on `velnor-runner` on the owner's Mac.

The standing rules, in short:

- Never ask the owner. Decide, and record each decision on the issue.
- Do the owner tasks yourself (#2884 registers the Mac host).
- The manager only coordinates. Subagents write, build, test and review.
- Models: Haiku 5.5 or Sonnet 5.5, very rarely Opus 5.5, never Fable, and never xhigh or max effort.
- Build and verify locally through mise and mbx, use stacked PRs, and run only the checks that the changed paths need.
- File every friction as a Bug in Triage.
- Stop only when every issue under #2876 is closed.

Later owner instructions, pasted as "Complete Velnor Speed M1" and "Speed M1: unblock delivery and continue to acceptance", add these rules:

- Bounded machine-wide admission: one expensive verification stream on the Mac at a time.
- Cache is advisory. The merge gate is Required, HEADGREEN, resolved threads, and an independent final-head review.
- No label toggles or reruns by default.
- A test plan is reviewed before tests are written, and every kept test is proved red then green.
- Release chain: #3313, then a release, then #3248 adopts it.
- #3033: close its findings and get exact-head security and general verdicts. Keep production admission closed until #2931's integrated path passes.
- #2884: register the Mac; then the #2900 and #2944 routing matrix and acceptance.
- C04a/C04b CI reuse.
- Preserve the staged patches and the holds on #574 and #3207.
- Keep #3335 open and out of the queue.
- Verdicts start with a `Reviewer:` line and end with `VERDICT: PASS|FAIL head=<40-hex>`.
- Finish with a Markdown scorecard.

The acceptance criteria are each issue's own "Done when" list. The initiative's own criteria are on #2876 and its epics (#2878, #2879, #2881 and others).

### The working method, as it evolved

- **The heavy lock.** Every expensive command goes through `handoff/speed-m1/manager/heavy.sh`. It is a FIFO lock with one slot, a priority file and a journal.
  - The lock state lives in `$HOME/.cache/velnor-heavy-lock*` on the Mac. The journal is `$HOME/.cache/velnor-heavy-lock.journal`.
  - A 2-slot trial caused swap pressure (58,204 swap-out pages), so the slot count went back to 1.
- **A light lane.** `HEAVY_CLASS=light` admits only `cargo check -p`, with 2 jobs. It catches compile errors before a heavy turn.
- **The builder brief.** `handoff/speed-m1/manager/builder-brief.md` is the standing brief that every agent read. It holds Addenda 1–5 and rules 5–12: verdict format, no lock for cheap commands, dry-run every batch, and so on.
- **Merging.** `land.sh <PR>` enqueues a PR in the merge queue and waits until it merges. `tmerge.sh` uses `taskrock` 0.5.2, invoked by its full path because PATH still resolves 0.2.1.

## 2. Work completed and current state

- **Merged:** about 41 PRs in this session. Among them:
  - the #3313 release chain: #3364, which prepared tools-v0.1.123, and the release itself, which is tagged, verified and qualified in lab PR tailrocks/velnor-lab#416;
  - #3033, the Linux job sandbox, merged as `18f7a7710a1de50387b4a1dfc5f89add11c959bd` after 9 rounds and three PASS verdicts on `f8d6a679`;
  - #3274 and #3282;
  - #3326, #3350 and many earlier ones.
  - The full list is in the "Decisions so far" logs of #2876 and its parent epics.
- **Main** was `bd1ca8c95c4b0390c8e7399bb131a6517e6984dd` at handoff.
- **#2884 is partly done.** Steps 1 and 2 are complete. Steps 3 and 4 found the inputs but did not run the generator proof. Steps 5–7 were never run. Details are in §4.
- **The decisions log** is the body of #2876 and the parent issue bodies, under "Decisions so far", plus issue comments. The key recent decisions:
  - #2884 registers now, with main's inventory at generation 1. The #2911 blocker was removed to break a cycle. See https://github.com/tailrocks/velnor-new/issues/2884#issuecomment-7270877800.
  - #3347's routing is an explicit opt-in, `[ci] route_by_job_authority = true`, behind a helper gate of 0.1.124. See #3347's comment `issuecomment-7264568618`.
  - A PR that was only restacked is reviewed statically (brief rule 9).
  - A test-only delta gets a delta re-verdict, and its red/green is proved only by the test reviewer.
  - The light lane was added as a trial (#2876 log, 02:05Z).
  - Bug #3385, filed in Triage, tracks #3298's unprivileged-identity test.

## 3. Remaining work, in priority order

1. **#2884: register the Mac host.** This is the critical path to #2900, #2944 and acceptance. The first action is in §4.
2. **Fix rounds with checkpoints.** Gate each one: one heavy acquisition per PR, light check first, dry-run the batch. Then push to its PR branch and get an independent exact-head verdict. The rounds:
   - #3322, with the merge of main resolved;
   - #3304;
   - #3251;
   - #3287, #3288 and #3299;
   - #3250, #3267 and #3312;
   - #3303;
   - #3309;
   - #3314;
   - #2975;
   - #3347 (no PR yet);
   - #3316 and #3320, which have their own section in the table below.
3. **Reviews still due.** Each needs its red/green proof.
   - #3265 at `39b337db`: its reviewer stopped before the proof.
   - #3278 at `35b50dd7`: its gate was killed mid-run.
   - #3298 at `e415ee42`: the batch was ready and never ran. The verdict must note bug #3385.
   - #3330 at `205fe77d` and #3332 at `9af6ece2`: the gate script and patches are ready.
   - #3285 at `b9ae3c75`: no gate has run yet.
4. **A2, the lane compile scope.** Read `manager/a2-design-v2.md`, the U0 spike checkpoint, and `SPIKE-FINDINGS.md`. Then build units U1–U7, then a release, then #3248 adopts it.
5. **#3347, then release 0.1.124, then #2900** (routing matrix, `manager/c0-2900.md`), then the host rotation to generation 2, then #2944 acceptance and #3348.
6. **Later work:**
   - C04a and C04b;
   - the bugs queued in `manager/queue.md`: taskrock check-run pagination, exit-144 kills, restack friction, and others;
   - closing parents that have no open children;
   - the final scorecard.
7. **Known issue.** Machine load comes from other projects that build outside the lock, with load averages of 180 to 318. Three orphaned zsh processes from an older session, pids 60420, 60393 and 60394, each use about 15% CPU. The owner can kill them.

## 4. Checkpoints

All checkpoints are in the repository https://github.com/tailrocks/velnor-new.git as `refs/heads/checkpoint/*`. None of them is merged.

The PR branches are untouched unless the table says so. The SHAs in this table were verified with `git ls-remote` by the agent that pushed each one, and the manager re-verified them all at handoff.

| Item | Checkpoint ref | SHA | Base or PR head | Verified state, and next step |
|---|---|---|---|---|
| #3322 (Closes #2998) | `checkpoint/3322-20261130` | `4ddee5d3212506c6c900579fcd1e7b65fb0c1b92` | merge of PR head `885ec1133c` and main `bd1ca8c95c`; keeps both `stage_hook` and `started` | Only the light `cargo check` ran, and passed. The PR had a PASS review (6108595621) at `885ec113`. Next: run the batch `/private/tmp/claude-501/w3322-scratch/batch.sh` (local only, see §6), fast-forward `feat/issue-2998`, re-verdict the conflict resolution, then merge. |
| #3304 | `checkpoint/3304-20261130` | `4d8072032a22df3307e9604045077b0fd8e2cd88` | PR head `dcd950f190` | Gates passed (45 passed, clippy, check). The mutant proof is partial. Next: merge main again, rerun the mutant with `--no-fail-fast`, push, update the body and the thread. |
| #3251 | `checkpoint/3251-20261130` | `400b52276b893b6dbee6d2fb111de3cc9651f146` | PR head `ffa9c3ada8` | Red/green is shown. The last clippy fix is not re-gated. Next: one batch, then push. #3280 and #3311 restack after it. |
| #3287 | `checkpoint/3287-20261130` | `a11cb95ab4f4da387740353585c745fcd7fd8be5` | rebased on #3278 `35b50dd79d`; PR head `d601a34c76` | Only clippy and check ran. Next: gate it, then push with `--force-with-lease`. |
| #3288 | `checkpoint/3288-20261130` | `ee80c68b3a88637c5ea12a9cecb5e391f8ce6e30` | PR head `2eed2740e6` | A docs-only rebase. Push after #3287. |
| #3299 | `checkpoint/3299-20261130` | `db7ae8dc0ba463283df6a99e283edd70038c6f76` | PR head `5c213ed7db` | Not gated. Next: gate it, then push. |
| #3250 | `checkpoint/3250-20261130` | `6562c78aef8b80b6fb2c8f1a25e5741527297624` | base main `60b00b3b7d`; PR head `4c36c039ff` | The new test was fixed but not re-run. |
| #3267 | `checkpoint/3267-20261130` | `f0112cb0e141a3b4500a4fc38be07178aa7232a4` | PR head `480877da12` | A restack only. Not gated. |
| #3296 | `checkpoint/3296-20261130` | `0767b9b2288f9c30d8fb2d45572c3abcd49fbb9e` | PR head `1fe143b268` | Gates passed and red/green is shown at this head. Push after #3250 and #3267. |
| #3312 | `checkpoint/3312-20261130` | `18e325bdfc420eac9a34017a756a3e86cba5f11b` | PR head `ac67629e9e` | Breaks went red. The clippy fix is not re-gated. 6 timeouts are attributed to load, unproven. |
| #3303 | `checkpoint/3303-20261130` | `bfa3929e98c30951b10229b7435c2a839a6682cc` | on #3285 `b9ae3c7575`; PR head `85dc62cee2` | Not gated. `.velnor/rust-metadata.json` must be regenerated with the pinned velnor-gen 0.1.119. |
| #3309 | `checkpoint/3309-20261130` | `2fab95e7ce94248c5e5707b3c49078832d5bd033` | merge of main `2bb440ffd9`; PR head `d32f18e06f` | Proved on Linux before the merge. The merged tree is not gated, and the metadata needs regeneration. |
| #3314 | `checkpoint/3314-20261130` | `a0f1874ffbf9f75596b27c15b51aaf6d3b13fe9b` | PR head `a2df0978a5`, which failed review | Gates passed (84 passed, clippy, check). Red/green shown, but outside the lock. No test-plan review. |
| #2975 | `checkpoint/2975-20261130` | `5a3812936034d7d96700e77f8a9c923ad58526ef` | rebased on main `bd9e82703e`; PR head `8f04b18066` | Only the light check passed. Test code has not compiled. |
| #3347 (no PR) | `checkpoint/3347-20261130` | `a95a6e268d7931e2862233fb30cd922fc3ab5cf1` | base main `60b00b3b7d` | Only the light check passed. Tests have not run. Open the PR with `Closes #3347` and `Refs #3028`. |
| A2 U0 spike | `checkpoint/a2-u0-spike-20261130` | `b02a14697f590b51492694453076855941c2d2a2` | main `031e11f81f` | A throwaway spike; never merge it. Read `SPIKE-FINDINGS.md`. The archive and stale-binary runs are still open. |
| Orphan snapshot, #3253 (issue 3006) | `checkpoint/wt3006-orphan-20261130` | `ae07aa07c52a7b3f70d3567129b771a38070eb9a` | `ddf59c39b2` | Uncommitted tracked edits, owner unknown (4 files under broker/). Review before use. |
| Orphan snapshot | `checkpoint/rvfix3265-orphan-20261130` | `6416353b58654b7c045be71c1174945b35aa0a49` | `56d8de54f0` | Probably a reviewer's mutation in a review scratch tree. It is most likely not work to keep. |
| Orphan snapshot | `checkpoint/rvfix3303-orphan-20261130` | `a4098c50090690e294715c245d15a386390fd572` | `85dc62cee2` | As above. |
| #3316 | `checkpoint/3316-20261130` | `8d22f43e3704a9f63b8ebb677e69ddc9c29417bd` | diverged from PR head `61a18ace1d`; merge base `cb348f4042` | 29 local commits, not gated. Decide how to reconcile with the PR branch before any push. Gate script: `final3029.sh`, local only. |
| #3320 | `checkpoint/3320-20261130` | `b920ace993f81dfe594d113373a7fac3d547da2d` | diverged from PR head `81e4597d76`; merge base `cb348f4042` | 39 local commits, not gated. Reconcile as for #3316. Gate script: `final3042.sh`, local only. |

PRs that need nothing new pushed, only a verdict or a merge:

- #3265 at `39b337db` and #3285 at `b9ae3c75`;
- #3278 at `35b50dd7`;
- #3298 at `e415ee42`;
- #3330 at `205fe77d` and #3332 at `9af6ece2`.

#3335 is out of the queue by the owner's rule. It has a PASS at `a95bdfe6`.

### #2884, the Mac host state

- **Step 1 is done.** There is no `velnor` machine and no stale OrbStack entry.
- **Step 2 is done.** The runner was installed by `mise run velnor-runner:install` from main `18f7a7710a` to `~/.local/share/velnor/bin/velnor-runner`, with sha256 `dfbd3eb8acf8baef4536d6c5795574a09c7a99735da39dab2572ee034e98e98f`. The file is mode 0700, with no ACL.
- **The host binary** is at `~/.local/bin/velnor-host`, from the same commit, with sha256 `286343511aedf744314b8454ab62539f090ca2fce7bf0078bb67833d2db9ffc8`.
- **The repository id** is `1390620900`.
- **The inventory's generator source SHA** is `1f61ad264d4b969954048fb8d77ac6e617c3eb2a`.
- **The artifact sha256** is inferred, not yet proved: `01e701cd06fbdc1e1fbd257356e5a07e2ab24384f9f07378f7658b9625c4841e`. It comes from the `[velnor-gen-binary]` linux-arm64 entry in `.velnor/rust-ci.lock`.
- **Not yet created:** the connection, the Keychain item, `host.toml`, the LaunchAgent and the `velnor` machine.
- **First action:** re-run the generator proof in `docker run --rm --platform linux/arm64 alpine:3`. Add `apk add --no-cache git` and `git config --global --add safe.directory /repo` first; the earlier run failed for want of git. `generate` must print the two SHAs above and leave `git status` clean.
- **Then:** run #2884's steps 5–7 exactly. The token goes in only as `gh auth token --hostname github.com | velnor-host connect ...`.
- **Untested risk:** `command -v orb` is `/opt/homebrew/bin/orb`, a symlink. The host's path-trust check may refuse it. If it does, report that; do not work around it.

## 5. Getting started

You need the following:

- a GitHub login with write access to tailrocks/velnor-new;
- mise, and from mise: mbx, cargo-nextest and alint;
- Docker or OrbStack, for the Linux builds and the live sandbox lane;
- the owner's Mac, for #2884 and the host acceptance.

```sh
git clone https://github.com/tailrocks/velnor-new.git && cd velnor-new
git fetch origin 'refs/heads/checkpoint/*:refs/remotes/origin/checkpoint/*'
git show origin/checkpoint/speed-m1-handoff-20261130:handoff/speed-m1/HANDOFF.md
git worktree add ../velnor-wt-<item> origin/checkpoint/<item>-20261130
cd ../velnor-wt-<item> && export MISE_TRUSTED_CONFIG_PATHS=$PWD && mise install && mbx doctor
git checkout -- mise.lock
```

Then read the repository's rules: `AGENTS.md`, its "Speed initiative" section, and `docs/goals.md`.

The full local gate is the `run:` steps of `.github/workflows/ci.yml` and `repository-checks.yml` that the changed paths select. Run tests only with `cargo nextest`, never with `cargo test`.

To use the lock, copy `handoff/speed-m1/manager/heavy.sh` out of the branch and run batches as:

```sh
nohup env HEAVY_LABEL=<stable label> heavy.sh bash <batch.sh> > <log> 2>&1 &
```

The merge gate: Required success on the exact head, 0 unresolved threads, and an independent `VERDICT: PASS head=<exact sha>`. Then use `land.sh <PR>`.

## 6. Gate scripts and local cleanup (revision 2)

The agents' gate and batch scripts, test-break patches and drafted PR bodies are now under `handoff/speed-m1/scripts/<item>/`. The machine paths given in §3 and §4 no longer exist; use these copies instead.

- **Paths inside the scripts** are absolute paths from the old machine: worktrees, scratch folders and the location of `heavy.sh`. Point them at your own checkout before running.
- **Every script needs the heavy lock:** run it through `heavy.sh` with a stable label, and do a dry run first.

**Removed from the owner's Mac** once the checkpoints were confirmed on the remote:

- the task's worktrees, local branches and scratch folders;
- the heavy-lock state;
- the two binaries built for #2884, `~/.local/share/velnor/bin/velnor-runner` and `~/.local/bin/velnor-host`. Rebuild them from main with `mise run velnor-runner:install`, plus a release build of `-p velnor-runner-cli --bin velnor-host`.

Nothing about the host registration (#2884) was created, so nothing about it needed removing.

## 7. Verification and gaps

- **Verified remotely at handoff:** every `checkpoint/*` ref in the table above, with `git ls-remote https://github.com/tailrocks/velnor-new.git 'refs/heads/checkpoint/*'`. This handoff branch as well.
- **Still only on the owner's Mac:**
  - **Agent scratch folders** under the Claude scratchpad `/private/tmp/claude-501/.../scratchpad/`: batch scripts, logs, gate scripts, break patches and PR body drafts. Each item's checkpoint commit has the code. The scripts can be recreated from the commands each report describes, and the key ones are in the table's "next step" column.
  - **Reviewer worktrees** left in place, at the exact PR heads:
    - `velnor-wt-rv3278-11585`
    - `velnor-wt-rv3330-3641`
    - `velnor-wt-rv3332-3641`
    - `.goals/rv-3298b-sonnet`
    - `velnor-wt-rv3265b-30801`

    They hold no unpublished work.
  - **Builder worktrees** left in place: `velnor-wt-*` and `velnor-wt-adm-*`. Each one's work is published as a checkpoint.
  - **Lock state** in `$HOME/.cache/velnor-heavy-lock*`. The queue tickets were cancelled by their owners; any leftover ticket has no live waiter.
  - **Worktrees under `.goals/homebrew-m1-work/`** (issues 3166, 3168, 3177, 3337) and `/private/tmp/velnor-receipt-debug.*` belong to other work streams (PRs #3371 and #3356). They are not part of this handoff, and the manager did not touch them.
- **Two stash entries** in the shared checkout (`stash@{0}`, issue 3337; `stash@{1}`, issue 3177) belong to the other work stream. They are not part of this task, and the manager did not touch them.
- **Successor access:** reading and pushing to tailrocks/velnor-new. Admin is needed only for the merge queue and labels.
- **Not verified:** whether a successor without the owner's Mac can do #2884, the live sandbox lane, or the host acceptance. They cannot; those need the Mac.

## 8. Merge attempt at handoff (revision 3)

Nothing could be merged at handoff. Every open PR of this initiative fails at least one part of the merge gate. The gate is Required success on the exact head, 0 unresolved threads, an independent `VERDICT: PASS head=<exact sha>`, and a base of `main`, plus the owner's holds. The blockers:

- **#3322:** PASS at `885ec1133c`, but the PR conflicts with main. The resolved merge is `checkpoint/3322-20261130` (`4ddee5d3212506c6c900579fcd1e7b65fb0c1b92`), a fast-forward of the PR branch. It has not been gated. It needs a gate run, a push to `feat/issue-2998`, and an exact-head re-verdict on the conflict resolution.
- **#3311 and #3301:** PASS at their exact heads, and clean. But they are stacked on #3280 and #3295, not on `main`, so their bases must merge first.
- **#3295, #3281 and #2975:** PASS on old heads, and now conflicting with main.
  - #2975's restack is `checkpoint/2975-20261130`, not yet gated.
  - #3295 and #3281 need a merge of main, then a re-verdict.
- **#3335:** PASS, but the owner said to keep it open and out of the queue.
- **#3265, #3285, #3278, #3298, #3330 and #3332:** no PASS verdict on their current heads yet. The review steps are in §3 and the scripts are in `scripts/`.
- **All other PRs:** they have the fix rounds in §4 still pending.

**Successor's first step on merges:** gate the #3322 checkpoint (`scripts/3322-merge/batch.sh`), fast-forward `feat/issue-2998`, get a re-verdict, then merge with `land.sh 3322`.
