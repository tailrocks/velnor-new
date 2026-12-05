# Tap pull-request experiment: third trial

The third trial ran the preregistered plan ([plan.md](../plan.md)) once, after the bounded `UNKNOWN` merge-state fix merged in the lab. It found a different failure from trial 2: the fresh proposal now passes every predicate, and the re-proposal fails on its third observation. Trials 1 and 2 are untouched (`../raw/` and `../trial-2/`).

## Fix and prerequisites

- Fix: [velnor-lab pull request 422](https://github.com/tailrocks/velnor-lab/pull/422), `fix: wait for determinate proposal merge state`, merged 2026-11-30T08:13:08Z as `85f49536838c971ce26a577f734e4dc3b2ffc087`. It closed [velnor-lab issue 421](https://github.com/tailrocks/velnor-lab/issues/421). Lab `main` was at that commit when the trial started, and its `tap-experiment.yml` contains the seven-attempt `UNKNOWN` retry.
- Setup: `tap-experiment.yml`, `tap-experiment-check.yml` and `tap-experiment-other.yml` were on lab `main`, and `SETUP_SHA` is `5225112d5038a4b896c9d3d20deca59fd3c4fa20` (`raw/setup.json`). This archive does not claim that these workflow files are byte-equal to the ones trial 2 used: trial 2 recorded no blob IDs, and this archive records none for the workflow files.
- Collision check (`raw/preflight.json`): no `tap-experiment` ruleset, none of the seven planned branches, and no open experiment pull request. Nothing pre-existing was touched.
- Cleanup was armed before the first write: a ledger of recorded resources, an idempotent cleanup program that was exercised once against the empty state, and a dead-man watchdog that runs the same cleanup on a deadline.

## Trial

One trial, one first dispatch. Every dispatch used the preregistered command form and the first returned HTTP 200 with `workflow_run_id`, `run_url` and `html_url` ([run 47472987771](https://github.com/tailrocks/velnor-lab/actions/runs/47472987771)).

| Measurement | Evidence | Result |
| --- | --- | --- |
| 1. Lab state and ruleset | `lab-before.json`, `ruleset.json` | pass. Ruleset 28801724 is active, targets exactly `refs/heads/tap-experiment`, and its readback equals the payload; the tuple `[true, true, 0, ["squash"]]` matches. |
| 2. Dispatch contract | `dispatch.json` | pass. Four accepted dispatches, all terminal. |
| 3. Fresh proposal | `fresh.json` | pass. [Pull request 423](https://github.com/tailrocks/velnor-lab/pull/423) at `10477b436a75efaa4ce55e2fec7ea053b57fd1a7`: `path=enabled` with the exact head, three required checks green with no approval, merged by the App 4 seconds after the last required check, merge commit `e2eb5e3db2083c356e96a28b34e7e16f3d1bda7c`, one parent, subject and trailer exact. |
| 4. Re-proposal | `rerun.json` | fail. Observations a and b pass, observation c fails. |
| 5. Strict queue | `strict.json` | not run |
| 6. Code-owner controls | `owned.json` | not run |
| 7. Direct-push controls | `direct.json` | not run |
| 8. Cleanup | `lab-after.json`, `cleanup.json` | pass |

### Measurement 4 in detail

[Pull request 424](https://github.com/tailrocks/velnor-lab/pull/424) is the re-proposal pull request.

- Observation a ([run 47481611393](https://github.com/tailrocks/velnor-lab/actions/runs/47481611393)): `hold` opened the pull request at `2c83c1acc4a67ebf978617a21885599a4228ceca` with `path=enabled`. Auto-merge was enabled before `Other required` completed, `Other required` failed, and the pull request stayed open and `BLOCKED`.
- Observation b ([run 47486519033](https://github.com/tailrocks/velnor-lab/actions/runs/47486519033)): the identical dispatch left the number, head, title and the auto-merge request (including its `enabledAt`) unchanged, with `path=none` and no new commit.
- Observation c ([run 47487213050](https://github.com/tailrocks/velnor-lab/actions/runs/47487213050)): in `RECORD.events` the auto-merge request was disabled and read back as absent before the push, the lease SHA equalled a's head, and the force push succeeded (`2c83c1a` to `ba253cfbfc0005d4a9300bcf53b4912c35342cd3`). The run then failed with `pull request readback was absent, malformed, or bound to a different state`. The first pull-request read after the push still reported `headRefOid` `2c83c1a`, so GitHub had not yet moved the pull-request head to the pushed commit, and the workflow's single post-push guard read rejected it. `RECORD` reports `path=none`, no `commitHeadline`, no `expectedHeadOid`, and no auto-merge request was enabled on the new head. `Other required` on the new head ([run 47488629207](https://github.com/tailrocks/velnor-lab/actions/runs/47488629207)) failed because its "Wait for requested auto-merge" step ran its 120-second bound without finding a matching auto-merge request and printed `timed out waiting for the matching auto-merge request` (excerpt of a read-only `gh run view --log`: `raw/other-required-new-head.json`). The pull request stayed open with the old title `experiment rerun hold`, and it never merged.

Both check workflows did run on the new head: `Tap experiment other` (run 47488629207, `failure`) and `Tap experiment check` (run 47488629236, `success`), both `pull_request` runs on `ba253cfb`, as `raw/rerun.json` `.observed.c.workflow_runs` and the `rerun-c.runs` receipt (2026-12-05T07:05:12.543Z) show. The predicate `c_both_workflows_new_head` therefore holds. The harness originally recorded it as `false`; the harness is not archived, so the reason is unknown. It was re-derived on 2026-12-05 from the `rerun-c.runs` receipt and confirmed by a read-only `gh api` read of the same runs list; the value, rule, source and times are in `.observed.predicate_derivations`. The correction does not change the verdict.

The `UNKNOWN` fix did its job; the new failure is a separate race in the lab workflow between a force push and the first pull-request read. This archive does not contain a fix for it.

Failed predicate: measurement 4, re-proposal, observation c (the pull request must update to the new head, enable auto-merge on it, merge, and squash as `experiment rerun three`). In `raw/rerun.json` the predicates that fail are `c_record_headline`, `c_title`, `c_merged` and `c_squash_subject`. Measurements 5 through 7 were not run because measurement 4 failed; each is recorded as `not_run` naming it.

### The `merge_wait` field of observation c

`raw/rerun.json` `.observed.c.merge_wait` is `{"waited_seconds":0,"expired":true}` and is the only `expired: true` in the archive. It is a field written by the trial harness, not an API receipt, and it is kept as recorded. By its name and by where the same field appears, it is the harness's wait for the pull request to merge: seconds waited, and whether the wait gave up. The same field reads `{"waited_seconds":1748,"expired":false}` in `raw/fresh.json`, where pull request 423 did merge. The harness source is not archived, so its exact definition and the reason this wait gave up at 0 s are not recorded, and this archive does not state one.

What the receipts do show: at 07:04:41 and 07:05:10 the pull request was open and `BLOCKED` with `auto_merge` null on the new head, and `Other required` had failed at 06:54:32. No merge could follow. That is consistent with a merge wait that gave up at once, but it is an inference. The 0 s is not a 180-minute expiry and not queue time; plan.md treats an expired wait as FAIL evidence, but the verdict does not rest on it, because observation c fails on the four predicates above. The reading and its receipts are in `.observed.c.merge_wait_reading`.

## Cleanup

Cleanup ran once after the failure, in the preregistered order, on the recorded resources only.

- Runs: all 13 recorded runs are terminal. The one still-queued `Rust CI` run of pull request 424 was cancelled.
- Pull requests: 424 was closed unmerged; 423 had merged and its head branch was deleted by the lab's `delete_branch_on_merge`.
- Ruleset 28801724 was deleted before its protected ref; then `tap-experiment` and `velnor/formula/rerun` were deleted. `matching-refs` is empty for every recorded branch.
- `allow_auto_merge` was restored to `false`. The before and after projections (settings, Actions permissions, ruleset identities and policies, open pull requests) are equal, and the four original rulesets and five original open pull requests are unchanged.
- The three workflow files remain on lab `main` for the later `t20` task.

A scan of `raw/` finds no credentials. The strings `AUTHORIZATION: basic ***` and `x-access-token` that appear in saved job logs are the Actions-masked value and the workflow source text.

## Deviation: runner queueing

This is a deviation from a smooth run, not a measurement result. GitHub-hosted `ubuntu-24.04` jobs of the experiment workflows queued for between 7 and 73 minutes before starting (`raw/queue-times.json`; the pull-request check runs of pull request 423 waited about 73 minutes). The plan sets no numeric bound for runner queueing, only that an expired wait or missing check is a failure. A per-wait bound of 180 minutes was chosen during the run; it is not preregistered and was chosen because of this queueing. No harness wait recorded in the archive reached it: the longest recorded `waited_seconds` is 2015 (33.6 minutes, the dispatch wait of `rerun-a`), and the one wait recorded as expired, `merge_wait` of observation c, records 0 seconds (see above). The 72.8 minutes is the longest job queue time in `raw/queue-times.json`, a different quantity from a harness wait; it does not show whether the bound was reached. The bound did not decide any outcome.

## Verification status

`docs/research/tap-pr-update/verify.ts` does not verify this archive. It was built for the trial-1 layout and still checks only that layout:

- Root: it reads `raw/` and `result.md` next to itself (`new URL("./", import.meta.url)`), so run in place it verifies trial 1, not `trial-3/`. It has no argument to point it elsewhere.
- Frozen captures: it compares the sha256 of the exact trial-1 `raw/` file set and of the trial-1 `result.md` to hashes written in the source.
- Dispatch: it expects the first dispatch to have failed with HTTP 422 and `status: "fail"`; this trial's first dispatch returned HTTP 200 and `dispatch.json` is `pass`.
- Projection layout: it reads `settings` and `rulesets` at the top level of `lab-before.json` and `lab-after.json`; here they are under `observed`.

A copy of `verify.ts` placed beside a copy of this archive prints nine `evidence check failed` lines (dispatch, ruleset readback, the before and after projections, the cleanup inventory and predicates, and the four live-state checks). Those failures say the verifier was built for another trial; they are not evidence about this one. The evidence for this FAIL is the receipts in `raw/` and the read-only API reads described here. A verifier for a real trial-2 or trial-3 archive is the work of [issue 3373](https://github.com/tailrocks/velnor-new/issues/3373), and `verify.ts` is unchanged in this pull request.

The `rust-root` and `rust-lab` check runs read `queued` in `raw/fresh.json` because that is their state when the `fresh.check-runs` command read them, at 2026-12-05T05:00:46.098Z (the time is recorded in that command's `at`). They are GitHub Actions check runs (app 15368) outside the three required checks, which were all `success` in the same read; no later snapshot of them is recorded.

The `ids.env` keys follow the plan. `RERUN_RUN_C` is the third rerun dispatch, the failing run. `FIRST_RUN` and `FRESH_RUN` are the same run. `RULESET_ID` is the ruleset this trial created.

Verdict: FAIL
