# Snapshot, cutoffs, commands and redaction

## Identity

- Repository: [tailrocks/velnor-new](https://github.com/tailrocks/velnor-new), base branch `main`. Initiative [#2876](https://github.com/tailrocks/velnor-new/issues/2876), [milestone 10](https://github.com/tailrocks/velnor-new/milestone/10).
- Observed remote `main` at the start (REST `commits/main`, 09:36:22Z): [`ca06dbf657`](https://github.com/tailrocks/velnor-new/commit/ca06dbf657132dc7aedc9a392efde6d82cf788b1) (full SHA `ca06dbf657132dc7aedc9a392efde6d82cf788b1`), tree `01e738b5b649cdb2aceeb7a7a59788d73ae8e2dd`.
- Observed remote `main` at the closing refresh (10:19:54Z): [`1e6db46c7d`](https://github.com/tailrocks/velnor-new/commit/1e6db46c7d6863e39cff3b3bec1f320359b28d4f), tree `192160351221ecdaae3f1e93a063f4eb1f1787b3`. This is the **observed main** of the report. Full SHA: `1e6db46c7d6863e39cff3b3bec1f320359b28d4f`. `main` advanced three times during collection: [#3317](https://github.com/tailrocks/velnor-new/pull/3317) at 09:45:47Z ([`d32228b3a9`](https://github.com/tailrocks/velnor-new/commit/d32228b3a9150331eef1e13e19ebb9f488eb5d05)), [#3259](https://github.com/tailrocks/velnor-new/pull/3259) at 10:03:59Z ([`cc4f4f224b`](https://github.com/tailrocks/velnor-new/commit/cc4f4f224b74f105866f4c2218cc67836b576580)), [#3271](https://github.com/tailrocks/velnor-new/pull/3271) at 10:12:42Z ([`1e6db46c7d`](https://github.com/tailrocks/velnor-new/commit/1e6db46c7d6863e39cff3b3bec1f320359b28d4f)). Git relations (branches, landings, worktrees) use [`1e6db46c7d`](https://github.com/tailrocks/velnor-new/commit/1e6db46c7d6863e39cff3b3bec1f320359b28d4f); open-PR detail was read against the 09:41Z heads and refreshed at 10:20Z.
- Prior audit commit [`df3d825b5d0d835d19a9fecde8ace9a670f465eb`](https://github.com/tailrocks/velnor-new/commit/df3d825b5d0d835d19a9fecde8ace9a670f465eb) (merge of [#3255](https://github.com/tailrocks/velnor-new/pull/3255), merged_at 2026-11-29T07:29:25Z; the commit time of the merge commit is 07:17:25Z) is an ancestor of the closing main, 9 commits behind it (observed).
- Publication base: the report branch was committed on `1e6db46c7d` and rebased onto `origin/main` at `7509a3b8eddde6986f02f59dc07178bf60c6095c` (committed 2026-11-29T11:10:31Z), where the earlier independent review ran. The published and current base is `a668a127a09442e6bf3a06efecc4a02f23131359` (see [09](09-independent-review.md)). The rebases had no conflicts; the diff against the published base is Markdown files under the new path only. The report content describes `1e6db46c7d` as the observed main, not the publication base.

## Snapshot interval and per-inventory cutoffs

Collection: **2026-11-29T09:36:22Z to about 10:40Z** (16:36:22 to about 17:40 ICT, UTC+07:00). ICT is Indochina Time. All other times in these files are UTC.

| Inventory | First read (UTC) | Last read (UTC) | Page completeness |
| --- | --- | --- | --- |
| Remote main SHA and tree | 09:36:22Z | 10:19:54Z | single object |
| Milestone 10 issues (REST list; GraphQL detail) | 09:36:36Z; 09:58:36Z | 10:20:06Z (REST recount) | 203 of 203; one GraphQL page set, 203 nodes |
| Open pull requests (REST list; GraphQL detail) | 09:36:42Z; 09:41:09Z | 10:20:06Z | 62 of 62; 60 of 60 at the refresh; no cursor left |
| Check runs, reviews and runs per PR head | 09:41:29Z | 09:44Z (62 heads); 10:25Z (13 moved or new heads); review verdicts rebuilt at about 11:23Z for the 10:20:00Z cutoff (method in [03](03-open-pull-requests.md)) | one paginated read per head |
| Remote branch refs | 09:36:45Z | 10:19:54Z | 318 of 318; 318 at the refresh |
| Closed and merged PRs (landings, timing) | 09:47:08Z | 10:12Z to 10:17Z (merged closing refs) | 16 pages of 100 = 1600 PRs (oldest closed 2026-10-23); window needed 11-26 onward, fully inside |
| Merge-group CI runs | 10:00:50Z | 10:01Z | 4 pages of 100: 160 runs since 2026-11-26 |
| Workflow runs (ci.yml 387, repository-checks.yml 246) since 2026-11-29T00:00Z | 10:02:03Z | 10:02:55Z | 6 pages each |
| Jobs of the 246 repository-checks runs | 10:02:55Z | 10:04Z | latest attempt only (`filter=latest`); earlier attempts not listed |
| Rulesets | 09:44:54Z | 09:45:02Z | 4 rulesets read |
| Org runner groups 4 and 5 and their runners | 10:01:25Z | 10:01:26Z | 12 + 1 runners |
| Worktrees | 09:48:00Z | 09:49:16Z | 71 entries |
| Staged patches (#3165 and the other) | 09:50:00Z | 09:50:56Z | 2 worktrees with staged entries |
| Mac samples | 09:55:22Z | 10:26:05Z | 3 samples (09:55:22Z, 10:01:25Z, 10:26:05Z) |
| launchd, OrbStack, heartbeat, host binary search | 09:56:02Z | 09:57:53Z | single read each |
| Store manifests, mbx scheduler summary | 10:08:51Z | 10:33Z | listing only |

Changes between the first and closing reads are disclosed where they occur: 4 PRs left the open set and 2 arrived ([#3259](https://github.com/tailrocks/velnor-new/pull/3259), [#3271](https://github.com/tailrocks/velnor-new/pull/3271), [#3317](https://github.com/tailrocks/velnor-new/pull/3317), [#3321](https://github.com/tailrocks/velnor-new/pull/3321) left; [#3324](https://github.com/tailrocks/velnor-new/pull/3324), [#3325](https://github.com/tailrocks/velnor-new/pull/3325) arrived); 14 remote refs moved, 3 were added and 3 removed; milestone items [#3009](https://github.com/tailrocks/velnor-new/issues/3009) and [#3010](https://github.com/tailrocks/velnor-new/issues/3010) closed; 11 open PR heads moved. A detail row records the head it was read for.

## Commands and exit codes (sensitive arguments removed)

All GitHub reads are GET requests or GraphQL queries; nothing was posted, edited, labelled, queued, re-run or dispatched.

- `gh api` REST: paginated lists (`issues?milestone=10`, `pulls?state=open`, `pulls?state=closed`, `git/matching-refs/heads/`, `actions/runs`, `actions/workflows/<file>/runs`, `orgs/…/runner-groups/<id>/runners`) and single objects (`commits/<sha>`, `commits/<sha>/check-runs`, `pulls/<n>`, `pulls/<n>/reviews`, `issues/<n>`, `issues/<n>/comments`, `rulesets`, `milestones/10`, `actions/runs/<id>/jobs`, `actions/jobs/<id>`, `actions/jobs/<id>/logs`). Exit 0 for each, except the first four job-log reads (exit 1: the response contains terminal escape sequences) which were repeated with `--allow-escape-sequences` (exit 0).
- `gh api graphql`: open PRs (first attempt used the wrong cursor variable name, so it re-read page 1 about 43 times, about 340 GraphQL points; its output was discarded and the query rewritten), milestone issues, merged PR closing references, closing-refresh PRs. Exit 0 after the rewrite.
- **Call count.** 575 invocations are logged in the collector's own call log (a paginated call counts once, regardless of pages), plus about 15 unlogged small reads (rate-limit checks, two main-SHA reads, PR state reads for [#3259](https://github.com/tailrocks/velnor-new/pull/3259), [#3271](https://github.com/tailrocks/velnor-new/pull/3271), [#3317](https://github.com/tailrocks/velnor-new/pull/3317), [#3321](https://github.com/tailrocks/velnor-new/pull/3321), [#3324](https://github.com/tailrocks/velnor-new/pull/3324), [#3325](https://github.com/tailrocks/velnor-new/pull/3325)). The exact total of HTTP requests is **unknown** (pagination multiplies it). Core rate limit: 2669/5000 remaining at 09:36Z (reset 09:52:47Z), 4524 at 10:01Z, 2492 at about 10:35Z. No call hit a rate limit; no wait was needed.
- Git (all through `git --no-optional-locks` with `GIT_OPTIONAL_LOCKS=0`, read only): `rev-parse`, `cat-file -e`, `merge-base --is-ancestor`, `rev-list --left-right --count`, `cherry`, `worktree list --porcelain`, `status --porcelain=v1`, `diff --cached --name-only`, `diff --cached --binary | hash-object --stdin | shasum`, `show <sha>:<path>`, `grep`, `ls-tree`, `log -1`. All exit 0 except `merge-base --is-ancestor` returning 1 for refs that are not ancestors (expected). **No `git fetch` of any kind**, including `--dry-run`, was run by this collector. Local `origin/*` refs advanced at about 10:18Z because another session fetched; objects for every remote tip were present locally by then.
- Mac: `sysctl`, `vm_stat`, `memory_pressure`, `uptime`, `ps -axo pid,pcpu,rss,stat,etime,comm`, `df -k`, `launchctl print gui/<uid>/<label>` (exit 113, service not found), `launchctl print gui/<uid>` and `print-disabled` (filtered for "velnor" and "actions.runner" only), `launchctl list`, `ls`, `stat`, `file`, `shasum -a 256`, `find` (bounded depth, no symlink following), `pgrep -x OrbStack`, `orb list -f json` (projection only), `jq` over the existing mbx scheduler log (numeric fields). All exit 0 except the `launchctl print` of the absent service.
- Not run: doctor, status, probe, any build, test, install, dispatch, rerun, Keychain access, service control, guest entry, Docker inspection, `mbx doctor`.
- Files read: `AGENTS.md`, `docs/implemented/ci-maintenance/repo-verification.md`, `.github/workflows/ci.yml` and `.github/workflows/repository-checks.yml` at [`ca06dbf657`](https://github.com/tailrocks/velnor-new/commit/ca06dbf657132dc7aedc9a392efde6d82cf788b1) and at the publication base, `.velnor/rust-ci.toml`, `crates/velnor-runner-host/src/rust_runner/controller/readiness.rs` at [`1e6db46c7d`](https://github.com/tailrocks/velnor-new/commit/1e6db46c7d6863e39cff3b3bec1f320359b28d4f), `.alint.yml`, `.rumdl.toml`, `hk.pkl`, `.config/nextest.toml` and `mise.toml` (prior packet), the taskrock `taskrock-goal` skill text (merge gate), issue and comment bodies cited in the text, and the prior packet and its review.
- Rate-limit and failure notes: the GraphQL cursor mistake above; the job-log escape-sequence refusal; no other error. Collected raw API output is private working data and is **not published**.

## Allowlists and redaction

- Fields kept: PR and issue numbers, state fields, head, base and merge SHAs, ref names, check and job names, conclusions, run, attempt and job ids, event names, timestamps, numeric resource readings, executable base names, file digests, safe relative file paths, review and comment ids for permalinks.
- Removed or aliased: the home directory (shown as `<home>`) and repository-parent path (`<repos>`), the account holder's name and e-mail, the PR-author account (shown as "author account" or "owner-account"), host and guest names (`HOST-A`, `GUEST-A`), the account name inside one launchd override label, raw logs, environment, process arguments, job payloads, tokens and the contents of any patch.
- The ICT label names the UTC+07:00 offset only.
- Local scan before staging: the tracked files were searched for the home path, the account name and e-mail, key and token prefixes and authorization-header markers. The result of that scan is not recorded in these files or in the PR body, and the scan was not re-run for the corrected head. The only secret-scan result for the corrected head is `bash scripts/secret-scan-worktree.sh` in the table below.

## Docs verification

The change is Markdown only under `docs/reviews/speed-m1-evidence-20261129T093622Z/`. The checks below were run again for this version (second round, after the independent review), on the tree rebased onto `7509a3b8ed`. Selection read from `docs/implemented/ci-maintenance/repo-verification.md`, `.github/workflows/ci.yml` (generated, jobs gated by `velnor-ci plan`; a docs-only change selects no Rust, policy or generator lane) and `.github/workflows/repository-checks.yml`. The always-on jobs are Jactionlint, Alint, Helper gates and Secret scanners; `rumdl` is a local `hk` check, not a CI job. No Rust build, test or `velnor-ci` build was run, no tool was installed (`mise ls --missing` printed nothing; every tool resolved from the existing install) and no workflow was changed.

| Check (CI job or hook) | Local translation | Exit |
| --- | --- | --- |
| `rumdl` (hk) | `rumdl check docs/reviews/speed-m1-evidence-20261129T093622Z` | 0 |
| Alint, config | `alint validate-config` | 0 |
| Alint, check | `alint check --fail-on-warning` (5 pre-existing info findings in other files, none in these files) | 0 |
| Alint, line-cap probe, private-name guard | `bash scripts/alint-line-cap-probe.sh` (runs the private-names unit tests and guard, the 401/400-line probe, the doctest and absolute-path rule tests) | 0 |
| Jactionlint | `jactionlint --config-file .github/jactionlint.yaml --format github --strict-exit --no-online --no-color --pyflakes= --shellcheck=shellcheck` | 0 |
| Helper gates, fetch tags | **not run**: `git fetch` is excluded for this audit; the check used the local `origin/main` and local tags (newest local helper tag `tools-v0.1.120`) | n/a |
| Helper gates, self-test | the `run:` block of the self-test step, verbatim, under `bash -e` | 0 |
| Helper gates, merge-queue test | `bash scripts/test-helper-gates-merge-queue.sh` | 0 |
| Helper gates, added gates against the base | `bash scripts/check-helper-gates.sh origin/main` (adds no gate) | 0 |
| Secret scanners, worktree self-test | `bash scripts/test-secret-scan-worktree.sh` | 0 |
| Secret scanners, versions | gitleaks 8.30.1, betterleaks 1.10.1, kingfisher 2.20.0 | 0 |
| Secret scanners, config test | `bash scripts/test-secret-scan-config.sh` | 0 |
| Secret scanners, working tree | `bash scripts/secret-scan-worktree.sh` (kingfisher) | 0 |
| Secret scanners, history | `gitleaks git` and `betterleaks git` with the workflow's arguments, run on the committed branch in an earlier round | not re-run for the corrected head; the earlier exit values are not recorded in these files or in the PR body |
| Not run (excluded: downloads) | the two scanner installers and "Test that the scanner pins ignore repository tool config" | n/a |

Correction round 2 ([09](09-independent-review.md)): on the correction commit, on the tree rebased onto `a668a127a0`, `rumdl check` on this directory, `alint check --fail-on-warning .` and `bash scripts/secret-scan-worktree.sh` were run again and each exited 0 (the scan reported 0 findings). The other rows of the table were not re-run in that round, because the round changed Markdown only; their exit values come from the earlier rounds. The new figures were recomputed with GitHub REST and GraphQL reads (read-only) at about 12:30Z to 13:05Z, plus a read-only `git diff --cached` digest of two worktrees and one `sysctl vm.swapusage` read; no build, test, fetch or probe ran.

The `velnor-ci plan` selection itself was not run (it needs a Rust build). Selection was read from the generated workflow conditions and `.velnor/rust-ci.toml`; if the plan selects a lane for these paths, that lane is an outstanding check for CI to confirm.
