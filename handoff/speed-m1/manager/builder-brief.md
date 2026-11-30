# Builder brief (shared by the cluster builders of the speed initiative #2876)

Repo: /Users/donbeave/Projects/tailrocks/velnor-new. Do not edit the main checkout.

For each issue in your cluster, in the order given, use the skill taskrock:taskrock-issue. Run taskrock as `~/.local/share/mise/shims/taskrock`. First run `~/.local/share/mise/shims/taskrock claim <issue link>`; exit 0, or "already yours", means go on.

## Stacking
- The first issue branches from origin/main.
- Each next issue in the cluster branches from the previous issue's branch, and its PR targets that branch (`gh pr create --base <previous branch>`). One PR per issue. Its body has "Closes #N", the Test plan, the Done when commands with their exit codes, and the Claude Code attribution line at the end.
- Open each PR READY (not draft) with --body-file, and add the ci:run label (REST).
- Do NOT wait for CI between issues. Push, open the PR, then start the next issue at once.

## Worktree
- One worktree per issue, OUTSIDE the session scratchpad and NOT under /tmp, e.g. /Users/donbeave/Projects/tailrocks/velnor-wt-<issue>-<random>.
- Run `export MISE_TRUSTED_CONFIG_PATHS=$PWD; mise install; git checkout -- mise.lock; mbx doctor`.
- Every Rust command goes through mise and mbx. Never cargo test; use cargo nextest.

## Each issue
- The issue body is the spec: its Cause, Decisions, Steps, Done when and Out of scope. If a fact in it is wrong (a moved file or a changed name), adapt and say so in the PR body. If a decision is wrong, stop that issue and report why.
- Tests: integration-first through public APIs, no mocks of owned code, behavior assertions.
  - Show each new test red under a single-site break of the fix, then green. Put the lines in the PR body.
  - Stress new async tests with `--stress-count 10`.
- Gate: the issue's Done when commands, plus narrow nextest on the changed crates, clippy `-D warnings` on them, fmt --check, and `velnor-gen check --verify-release` when generated files or workflows change. Echo `$?` after each command, with no pipes.
- Run only the checks the changed paths need.

## Rules
- No code comments in any language (SPDX only). Files at most 400 lines.
- Commit with `git commit -s` (committer Alexey Zhokhov <alexey@zhokhov.com>). Push with `git -c url.https://github.com/.insteadOf=git@github.com: push`.
- Never force-push, except `--force-with-lease` to restack your own branches.
- Prefer REST; on "rate limit" wait 2 minutes and retry.
- Work in the FOREGROUND: run long commands directly with a timeout up to 600000 ms, never as background jobs or monitors.
- Keep scratch only in your own random folder; never write into the shared scratchpad root.
- Never delete anything under /private/tmp/claude-501/. NEVER pkill or killall.
- Do not create or delete OrbStack machines. Never touch the real keychain or the real velnor-host state. No Docker unless the issue requires it, and mount only copies.
- Do not merge. No subagents.
- Remove each worktree after its PR is pushed (`git worktree remove`, `git worktree prune`), and run `mbx clean` first.

## Return
A table: issue, PR number, branch, base, head SHA, the red/green lines, gate exit codes. Then anything skipped and why, and any friction (taskrock or Velnor) for a Bug.

## Addendum (03:27 UTC): the GraphQL budget is shared and spent until 03:48 UTC
- Skip `taskrock claim`. The goal manager claims for you; nothing else hands out these issues.
- Use REST only. Never use `gh pr view`, `gh issue view`, `gh pr checks`, `gh pr create`, `gh pr edit` or `taskrock`, because those use GraphQL.
  - Read an issue with `gh api repos/tailrocks/velnor-new/issues/N`.
  - Open a PR with `gh api -X POST repos/tailrocks/velnor-new/pulls -f title=... -f head=<branch> -f base=<base> -F body=@<file> -F draft=false`.
  - Add a label with `gh api -X POST repos/tailrocks/velnor-new/issues/<pr>/labels -f 'labels[]=ci:run'`.
  - Read CI with `gh api 'repos/tailrocks/velnor-new/actions/runs?head_sha=<sha>'`.
- Test plans: no subagents. Write the plan in the PR body, and show each new test red under a single-site break and then green. The goal manager's independent reviewer approves the plan and checks the red/green.

## Addendum 2: checks reviews keep catching. Run them before every push.
- `alint --config .alint.yml --fail-on-warning check .`: every Rust file must be ≤400 lines.
- `cargo check --locked -p <crate>` with NO features, for every crate you touched. PR CI skips this check, so a missing `#[cfg(feature = "test-support")]` breaks main.
- Add `--features test-support` to velnor-runner nextest commands. If an issue's Done when lacks it, fix the Done when.
- When you change behaviour that mirrors actions/runner, record it in docs/proposed/github-actions-reference.md, citing file:line at the pinned version.
- NEVER use `git stash`. The stash list is shared by every worktree of the repo, so a pop can apply another builder's work. For a baseline check, use `git diff > <your scratch>/p.patch`, `git checkout -- .`, then `git apply <patch>`, or use a second detached worktree.
- If you change any Cargo.toml (dependencies or features), run `cargo run --locked -p velnor-gen -- --root . check` before pushing. If it reports that .velnor/rust-metadata.json differs, regenerate it with the pinned Linux velnor-gen, because macOS generate refuses. Use a throwaway container or OrbStack machine, on a real git clone whose origin is https://github.com/tailrocks/velnor-new. CI's rust-plan fails otherwise.
- Use state-based waits in tests: wait on the request log, the heartbeat phase or a file. Never use fixed sleeps.

## Addendum 3 (owner instruction, 2026-11-29 12:30Z; overrides anything above)

1. **One expensive stream across the whole Mac.** Every expensive command runs through the machine-wide lock: `/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/mgr/heavy.sh <command...>`. Set `HEAVY_LABEL=<pr-or-issue>` so the owner file names you.
   - **What counts as expensive:** cargo/mbx build, check, clippy, nextest, `cargo run`, mise install of toolchains, VM or OrbStack work, and the sandbox live lane.
   - **Batching:** batch your gates into ONE locked invocation (for example `heavy.sh bash -c 'cmd1; echo rc1=$?; cmd2; echo rc2=$?'`) instead of taking the lock many times.
   - **Release promptly:** never hold the lock while you read, think or wait on CI.
   - **Not expensive:** git, gh, reading and editing files, alint, rumdl and fmt --check. These run outside the lock.
2. **Cache is advisory.** The merge gate is the `Required` context, HEADGREEN, resolved threads and an independent final-head PASS. A red `Cache` job alone never blocks. Report it, but do not "fix" it in your PR unless the PR touches cache behavior.
3. **No CI label toggles or reruns by default.** Before you touch `ci:run`, check whether a run for the exact head is already queued, running or finished (`actions/runs?head_sha=<sha>`). Toggle only when no run for that exact head exists after your push and the label is required to start one. State which case applied.
4. **Test plans.** Before you write or change a test, get an independent behavior-level test-plan review, unless the brief says it was already reviewed. Ask the goal manager (in your report) if no reviewer is available, and record the deviation accurately in the PR body.
5. **Proof record.** In the PR body or your report, record the head, base and tree SHAs, tool versions, features, the exact commands and their exit codes. Before a push, run the full local `run:` steps that the changed paths select from both ci.yml and repository-checks.yml.
6. **Waiting.** Use `gh event listen` or polls of at least 3 minutes. The REST budget is shared by every agent. Run `gh api rate_limit` before long polls.

## Addendum 4 (owner instruction, 2026-11-29 14:15Z)

1. **taskrock.** Use only the verified client `TR=/Users/donbeave/.local/share/mise/installs/cargo-https-github-com-tailrocks-taskrock/tag-v0.5.2/bin/taskrock`. The `taskrock` on PATH is 0.2.1, so never call it by bare name. Record `$TR --version` in your report.
2. **Verdicts.** A verdict is a submitted PR review: one line starting with `Reviewer:` and a final nonblank line `VERDICT: PASS|FAIL head=<full 40-hex sha>`. Only the actual reviewer submits it. Never carry an old verdict over to a new head.
3. **Merges.** `taskrock pr merge` output `queued` means the PR is queued, not merged. After a merge, verify the squash commit on main and read `retarget_failures` and `retarget_error`. A changed base field does not certify a child's diff or checks.
4. **Heavy lock.** heavy.sh now journals request, acquire and release to `$HOME/.cache/velnor-heavy-lock.journal`, and honours a priority file. Keep the lock until your command and its children exit. Do not nest it. Never hold it while you wait on review, CI or anything else.
5. **One PR per acquisition.** Take the heavy lock for one PR's batch at a time, and release it between PRs so priority work can get in. Measured at 14:18–14:33Z: one review batch covering three PRs held the slot for about 1h50m while 5 contenders waited. CPU idle was 0% the whole time. The pressure comes mostly from load outside this goal (another project's rustc 1.99.1 builds, and fseventsd at about 130% CPU), so a second slot would not add capacity.
6. **Keeping your place in line.** heavy.sh now keeps your queue position across re-requests for the same `HEAVY_LABEL`, so a tool timeout no longer sends you to the back. Use one stable label per PR, and re-request with that same label.

## Addendum 5 (owner, 2026-11-30): cost-efficient models

The user's rule is Haiku 5.5 and Sonnet 5.5 only; Opus 5.5 very rarely; no other model and never Fable. Always pick the cheapest model and effort that can do the task.

| Work | Model | Effort |
|---|---|---|
| Mechanical work, result collection, tracker edits, cleanup | Haiku | medium |
| Building | Sonnet | medium |
| Ordinary reviews and verification | Sonnet | medium |
| Security or runner-protocol reviews, and hard root-cause work | Sonnet | high |
| Anything | never xhigh or max | — |
7. **Check a script before you queue it.** A failed batch costs a full trip through the queue, often hours. Before you queue: run `bash -n <script>`; make sure every directory the script writes to exists; and confirm each command exists (`type cargo nextest`, and so on). Plain `cargo` already goes through mbx via the mise wrapper; `mbx cargo` is not a command. Keep `set -u`/`set -e` off in gate scripts, or guard every variable, so one failure does not abort the rest.
8. **Detach long queue waits.** A queued heavy.sh call that waits for hours can be killed (exit 144) while still in line. Start long batches detached: `nohup env HEAVY_LABEL=<label> .../heavy.sh bash <script> > <log> 2>&1 &`. Then watch the log with a monitor, and keep one stable label so your place in line survives.
9. **Reviewing a restack: no new heavy proof needed.** When a PR is only restacked or conflict-resolved and its tests are unchanged from a head whose red/green an earlier independent review proved, the reviewer may verify statically. That means: a range-diff showing only `=` commits, or a named and checked conflict resolution; the builder's locked gate on the new head; Required success on the exact head; and 0 unresolved threads. No new heavy red/green run is needed. State that basis in the verdict.
10. **Light lane, for fast compile feedback.** Before you queue a heavy batch that compiles changed code, run `HEAVY_CLASS=light HEAVY_LABEL=<label>-chk /private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/mgr/heavy.sh cargo check --locked -p <crate> [--features <f>]` once per touched crate. It has its own single slot, 2 build jobs, and no `--all-targets`, `--tests` or `--workspace`. Fix every compile error it shows, then queue the heavy batch. A heavy turn lost to a compile error that the light lane would have caught is a builder error.
11. **No lock for cheap commands.** `mbx clean`, `cargo fmt`, `alint`, `git` operations and `gh` calls never go through heavy.sh. Queueing one wastes a heavy turn for the whole machine.
12. **Dry-run every batch before you queue it.** Write batch scripts so that `DRY=1 bash batch.sh` prints each command argv, with `printf "%q "`, instead of running it. Pass cargo arguments as bash arrays, never as one quoted string. Run the dry run, read every argv, then queue. A heavy turn lost to word-splitting or a wrong flag is a builder error.
