# Homebrew M1: supervisor handoff

**Read the main handoff first.** The Codex manager wrote it: branch `checkpoint/homebrew-m1-20261130-handoff` in https://github.com/tailrocks/velnor-new, commit `2d0a32489edb83a4ca2986837d3f02462451fdf3`, file `handoff/homebrew-m1/HANDOFF.md`. It names the active checkpoints:
- `checkpoint/homebrew-m1-20261130-zigbuild` (#3166);
- `checkpoint/homebrew-m1-20261130-macho` (#3168);
- `checkpoint/homebrew-m1-20261130-cache` (#3337);
- the `wip/homebrew-m1-20261130-*` alternatives.

This file is the supervisor side: the plan records, the goal prompt, the supervisor's interventions, and a second full set of per-worktree snapshots, `checkpoint/homebrew-m1/*`, listed in `checkpoints.tsv`. Where the two sets differ, prefer the Codex manager's named checkpoints for active work. The per-worktree snapshots are a superset kept for recovery.

Written 2026-11-30 by the supervising Claude Code session when the owner stopped the task. The task's live state is on GitHub, in issues, PRs and taskrock claims. This branch adds what was only on the supervisor's machine: the goal prompt, the plan records, the manager's notes, and checkpoint refs for every unpublished worktree state.

## Goal and plan

**Original request.** Plan, then build through Codex:
- **velnor-gen.** It builds every release platform on Linux with cargo-zigbuild.
- **Taps.** It generates self-updating Homebrew taps. A tap-only bot GitHub App opens formula PRs, and the tap's check workflow is protected by Code Owner review.
- **Migrations.**
  - velnor-new itself: velnor-gen and velnor-ci go through `tailrocks/homebrew-tap`.
  - taskrock: it ships through brew.
  - jackin: it goes through `jackin-project/homebrew-tap`, with a stable channel and a preview channel and an opt-in macOS runner.
- **Routing.** Codex runs every task: builders on `gpt-6-luna` or `gpt-6.1-terra`, reviewers on `gpt-6.2-sol`, never `gpt-6.2-astra`.

**Plan of record.** These are taskrock initiatives, milestone `Homebrew M1`:
- tailrocks: https://github.com/tailrocks/velnor-new/issues/3159 (project https://github.com/orgs/tailrocks/projects/14). It has 66 planned issues across velnor-new, homebrew-tap, taskrock and velnor-lab.
- jackin: https://github.com/jackin-project/jackin/issues/1341 (project https://github.com/orgs/jackin-project/projects/1). It has 13 planned issues, and its blockers link to the tailrocks issues.

The acceptance criteria are each issue's `Done when`. The initiative is done when every issue of the milestone in every repository is closed.

**Records in this folder:**
- `plan/design.md`, `plan/breakdown.md` and `plan/resolutions.md`: the design, the decisions and the resolutions from three Sol review rounds.
- `plan/overnight-decisions.tsv`: decisions the planner made without the owner.
- `goal/homebrew-m1.md`: the Codex `/goal` prompt, including its dated `## Supervisor changes`.
- `goal/resume.md`: the supervisor's resume procedure.
- `goal/watch.log`: one line per supervisor intervention.
- `goal/supervise-codex-prompt.md`: the generic Claude Code supervisor prompt.
- `codex-notes/`: the Codex manager's draft bodies, formal review notes and `decisions.tsv`.

**Changes to the plan, and why:**
1. **Owner decisions are made by the agent.** The owner asked for full autonomy, so the goal prompt delegates every Owner decision to the manager, which takes the Recommended answer. GitHub App creation was done through computer use. The only owner-only step left is a 1Password sign-in.
2. **#3177, the lab evidence verifier, was replanned** after it failed 12 review rounds across 4 PRs (#3321, #3328, #3349, #3361). Its Done-when was open-ended. Each round, the reviewer found a new mutation of a synthetic PASS fixture. Its new body is a closed list of named cases, and a PASS verdict fails closed with `PASS verification not implemented`. It merged as PR #3379. The PASS path moved to #3373. The lab dispatch fix moved to velnor-lab#417: unquoted YAML `yes`/`no` choice values had caused HTTP 422. Every Done-when now carries a reviewer rule: FAIL only for a listed case, or for a false accept or false reject on the committed fixtures. Any other finding becomes a follow-up.
3. **An advisory check doesn't hold a merge.** A failing check that the ruleset doesn't require, and that the change didn't cause, no longer holds a merge. It is filed as a Bug instead. The example is velnor-lab#419, a `Cache` false positive on a YAML-only PR.
4. **The Codex thread was restarted once.** The provider cyber-safety filter blocked a turn after raw worker logs entered the manager's context. The manager now reads only result files and exit statuses.

## Work completed and current state (2026-11-30)

- **Plan issues:** 13 of 82 closed.
- **Issues filed during the run:** 35 of 38 closed. These are decisions, Bugs and successors.
- **Unblocked earlier:** both root App tasks, tailrocks/homebrew-tap#1 and velnor-lab#396; the jackin App task, jackin#1343; and the Nextest timeout, #3207.
- **Merged highlights:** the #3177 evidence checker (PR #3379), the lab experiment workflows (velnor-lab#414 and #416), the lab dispatch fix (velnor-lab#418), and the tools releases 0.1.119 through 0.1.123.
- **Lab trial 2:** published under #3377, now closed. Its run, https://github.com/tailrocks/velnor-lab/actions/runs/46373711533, ended in failure. The FAIL verdict is archived by PR #3386 under `docs/research/tap-pr-update/trial-2/`, per decision #3374.
- **Lab trial 3:** #3388, open. It stopped before dispatch.
- **Builds in progress at the stop:**

  | Task | PR | Branch | State |
  |---|---|---|---|
  | #3166, musl zigbuild targets | #3371 (draft) | `feat/issue-3166` | Round 2. Fix: keep the Zig and cargo-zigbuild install scoped to release jobs |
  | #3337, Cache prune bug | #3356 | `feat/issue-3337` | Open |
  | #3168, `release check-macho` | none | `feat/issue-3168` | Local, with uncommitted work |

- **Codex manager:** its goal is paused (`/goal pause`) in Rex tab `homebrew-goal`. Its builders are stopped. Restart it with `/goal resume` in that tab, or start a fresh `/goal` that reads `goal/homebrew-m1.md`.

## Remaining work, in priority order

1. **Lab trial 3 (#3388) and PASS verification (#3373).**
   - Most of the remaining plan waits on a PASS lab trial.
   - First action: read #3377's trial-2 result and #3388's body, decide why trial 2 failed, then run trial 3.
   - Done when #3388 publishes a verdict.
   - #3373 then verifies a PASS, and velnor-lab#401 is blocked on #3373.
2. **#3166.** Finish round 2 on PR #3371, starting from checkpoint `checkpoint/homebrew-m1/velnor-3166-current-main`. Done when the PR merges with Sol `VERDICT: PASS head=<sha>`.
3. **#3337 (PR #3356)** and **#3168.** #3168 is in the checkpoint `checkpoint/homebrew-m1/velnor-3168-stacked`.
4. **Then the queue.** Everything else is blocked: 41 tailrocks and 4 jackin tasks.
   - Owner tasks: tailrocks has 10 (tag pushes, tap activation, brew installs on the Mac) and jackin has 4. They become actionable as their blockers close.
   - Run `taskrock ready <initiative> --json --stacked` for the live queue.
5. **Known open issues:**
   - velnor-lab#419, the advisory `Cache` false positive.
   - #3374's trial-2 evidence path must match #3373 and velnor-lab#401.
6. **Open questions:**
   - Whether a PASS lab trial is reachable with the tap-bot App design.
   - Whether the root zigbuild tool pins from decision #3380 hold up in CI.

## Checkpoint locations

The full table is `checkpoints.tsv` in this folder:
- one row per worktree of the local manager directory `.goals/homebrew-m1-work`;
- for each: the repository, the branch, the base SHA, the remote checkpoint ref and its SHA, the dirty-entry count and a status (`remote`, `published` or `skipped`).

Every `checkpoint/homebrew-m1/<worktree>` ref is a snapshot commit:
- **Parent:** the worktree's HEAD.
- **Tree:** HEAD plus every staged, unstaged and untracked non-ignored file at the stop.

To resume one:

```sh
git fetch origin refs/heads/checkpoint/homebrew-m1/<worktree>
git switch -c <work-branch> FETCH_HEAD~1   # the original HEAD
git restore --source=FETCH_HEAD --worktree -- .   # bring back the uncommitted state as unstaged changes
```

Code on GitHub:
- **Open PR heads:** each is in its PR.
- **Merged work:** it is on `main` of each repository.

## Getting started

```sh
gh auth login            # needs write to tailrocks/* and jackin-project/*; admin for owner tasks (rulesets, tags)
mise use -g taskrock@0.5  # or brew install tailrocks/tap/taskrock once the tap is live
git clone https://github.com/tailrocks/velnor-new && cd velnor-new
git fetch origin 'refs/heads/checkpoint/homebrew-m1/*:refs/remotes/origin/checkpoint/homebrew-m1/*'
taskrock ready https://github.com/tailrocks/velnor-new/issues/3159 --json --stacked
taskrock ready https://github.com/jackin-project/jackin/issues/1341 --json --stacked
```

- **Build and verify:** follow each repository's `AGENTS.md`. velnor-new uses `mise` tasks, and its gates run through velnor-ci.
- **Codex:** start it with `codex` (profile `~/.codex2`, plugin `taskrock@taskrock` 0.5.x), then `/goal Read handoff/homebrew-m1/goal/homebrew-m1.md …`.
- **Supervisor:** the token-free watcher is `essential-mise-config` `bin/codex-goal-watch.ts`, and its procedure is in `docs/codex-goal-watch.md`.

## Verification and gaps

- **Checkpoints:** each checkpoint ref was read back with `git ls-remote` against the expected SHA. The results are in `checkpoints.tsv`.
- **This file:** it was read back from the remote branch after the push.
- **Stashes:** the two velnor-new stashes, the #3337 gates and the #3177 verifier, were dropped locally during the Codex cleanup. They are preserved as `checkpoint/homebrew-m1/stash-0-velnor-new` (`955398a6`) and `stash-1-velnor-new` (`51d578b9`).
- **Lost scratch notes:** six non-git scratch folders (`goal-3166-*`, `goal-3168-benign-fixtures`, `goal-3177-final-continuation`, `goal-3337-script-proof`), holding a draft `decision.md`, a `plan.toml` and `cold-build-proof.ts`, were removed by the Codex cleanup before the supervisor captured them. Their decisions were filed on GitHub. Whether they held anything else is unknown.
- **Visibility:** tailrocks/velnor-new and tailrocks/velnor-lab are public, so these checkpoint branches are world-readable. Nothing was excluded for secrets.
- **Secret scan:** `gitleaks dir` on this folder found no leaks.
- **Not published, by design:**
  - the manager's raw `*.log`, `*.result` and `*.exit` files in `.goals/homebrew-m1-work`, which may hold raw tool output;
  - the Rex tab's scrollback.

  They stay on the owner's Mac. The decisions they led to are on GitHub as issue and PR comments.
- **Not verified:** a successor's access. It needs write access to tailrocks and jackin-project, and admin rights for the owner tasks.
