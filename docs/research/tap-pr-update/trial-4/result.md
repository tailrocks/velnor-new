# Tap pull-request experiment: fourth trial

The fourth trial ran the preregistered plan ([plan.md](../plan.md)) once, after the post-push head fix and the lagging-read fix merged in the lab. The fresh proposal and the re-proposal, including observation c that failed in trial 3, now pass. Measurement 5 fails under the preregistered evaluator because of two defects in this trial's harness. Measurement 6 fails on predicates that GitHub's GraphQL `reviewDecision` field cannot satisfy for a ruleset-required review. Measurement 7 was not run. Trials 1, 2 and 3 are untouched (`../raw/`, `../trial-2/`, `../trial-3/`).

## Fix and prerequisites

- Fix 1: [velnor-lab pull request 426](https://github.com/tailrocks/velnor-lab/pull/426), `fix: wait for the pushed head before the re-proposal guard decides`, merged 2026-12-05T11:01:05Z as `943f9dab16b25706ffbcd49b01a302f04d176013`. It closed [issue 425](https://github.com/tailrocks/velnor-lab/issues/425).
- Fix 2: [velnor-lab pull request 428](https://github.com/tailrocks/velnor-lab/pull/428), `fix: record lagging reads as objects and retry an empty create read`, merged 2026-12-05T17:02:40Z as `a8c4b5067bbd19b3e25f1b14421a1138ce77995a`. It closed [issue 427](https://github.com/tailrocks/velnor-lab/issues/427).
- Receipts (`raw/preflight.json`, written before any write): both merge commits are ancestors of lab `main`; `settle_pr_read`, `read_pr_settled`, `read_rest_settled`, the `try fromjson catch` object read and the seven-attempt `UNKNOWN` retry are present in `tap-experiment.yml` on `main` (workflow blob in `raw/preflight.json`); the check and other workflow blobs on `main` equal the blobs at `SETUP_SHA` `5225112d5038a4b896c9d3d20deca59fd3c4fa20`; the App identity, both App secrets and the owner's admin permission are as planned.
- Collision check (`raw/preflight.json`): no `tap-experiment` ruleset, none of the seven planned branches, no open experiment pull request, and no `tap-experiment.yml` run queued or in progress. Nothing pre-existing was touched. Open pull request 429 (`chore/ubuntu-26.04-runners`) belongs to someone else and is in the before and after projections.
- Cleanup was armed before the first write: a ledger of recorded resources, an idempotent cleanup program that was exercised against the empty ledger (`raw/cleanup-armed.json`, reads only), and a dead-man watchdog (cleanup after 120 minutes of stale harness heartbeat, re-checked after two more minutes).
- The harness is archived in `harness/` and was committed before the trial (`bde8145f99`). Later edits to it are Deviations 1 and 2 below and the re-derivation script `harness/rederive-strict.ts`. Its evaluators reproduce trial 3's recorded outcomes from the trial-3 receipts (`harness/evaluate.test.ts`) and 18 more cases on synthetic receipts (`harness/evaluate-controls.test.ts`).

## Results

| Measurement | Evidence | Result |
| --- | --- | --- |
| 1. Lab state and ruleset | `lab-before.json`, `ruleset.json` | pass. Ruleset 28823919 is active, targets exactly `refs/heads/tap-experiment`, tuple `[true, true, 0, ["squash"]]`, normalized readback equals the payload. |
| 2. Dispatch contract | `dispatch.json` | pass. Eleven accepted dispatches (HTTP 200 with `workflow_run_id`, `run_url`, `html_url`), all terminal. |
| 3. Fresh proposal | `fresh.json` | pass, 11 of 11 predicates. |
| 4. Re-proposal | `rerun.json` | pass, 20 of 20 predicates, including observation c. |
| 5. Strict queue | `strict.json` | **FAIL** under the preregistered evaluator: `same_base`, `both_clean`. See Deviation 2. |
| 6. Code-owner controls | `owned.json` | **FAIL**: `owned_blocked_for_window`, `owned_approved`, `owned_stale_dismissed`, and the negative control was not run. |
| 7. Direct-push controls | `direct.json` | not run (names measurement 6). |
| 8. Cleanup | `cleanup.json`, `lab-after.json` | pass. |

Runs (all `workflow_dispatch`, all concluded `success`): [fresh 47547828896](https://github.com/tailrocks/velnor-lab/actions/runs/47547828896), [rerun-a 47554250886](https://github.com/tailrocks/velnor-lab/actions/runs/47554250886), [rerun-b 47556307926](https://github.com/tailrocks/velnor-lab/actions/runs/47556307926), [rerun-c 47556988948](https://github.com/tailrocks/velnor-lab/actions/runs/47556988948), [strict-a-open 47558625266](https://github.com/tailrocks/velnor-lab/actions/runs/47558625266), [strict-b-open 47559963006](https://github.com/tailrocks/velnor-lab/actions/runs/47559963006), [strict-a-merge 47561305468](https://github.com/tailrocks/velnor-lab/actions/runs/47561305468), [strict-b-merge 47561860506](https://github.com/tailrocks/velnor-lab/actions/runs/47561860506), [owned-1 47563692296](https://github.com/tailrocks/velnor-lab/actions/runs/47563692296), [owned-2 47565448673](https://github.com/tailrocks/velnor-lab/actions/runs/47565448673), [owned-3 47567080847](https://github.com/tailrocks/velnor-lab/actions/runs/47567080847). Pull requests: [430](https://github.com/tailrocks/velnor-lab/pull/430) fresh (merged, merge commit `adf95633e06f63585d9b081581436dc774ae26bf`), [431](https://github.com/tailrocks/velnor-lab/pull/431) rerun (merged), [432](https://github.com/tailrocks/velnor-lab/pull/432) strict-a (merged directly, `dfb0fe218bf9f210020ae347b8d414fbf49392a0`), [433](https://github.com/tailrocks/velnor-lab/pull/433) strict-b (rebuilt on that commit, head `ed51c6c630d3fd35c41587fb9ba36f5ff3436725`, merged), [434](https://github.com/tailrocks/velnor-lab/pull/434) owned (closed unmerged by cleanup).

### Measurements 3 and 4

- Fresh: pull request 430 passes every predicate: path `enabled` with the exact head, three required checks green with no approval, merged by the App, one parent, subject and trailer exact (`raw/fresh.json` `.observed.predicates`, evaluated at 2026-12-05T18:31:45Z).
- Re-proposal: observations a and b pass as in trial 3. Observation c now passes: the force push at `leaseSha` equal to a's head produced a new head, auto-merge was enabled on it (`commitHeadline` `experiment rerun three`), both check workflows ran on it, and pull request 431 merged with squash subject `experiment rerun three` (`raw/rerun.json`, evaluated at 2026-12-05T19:16:25Z). The race that failed trial 3 did not occur.

### Measurement 5: FAIL under the preregistered evaluator

`raw/strict.json` is exactly what the harness wrote: `same_base` and `both_clean` are `false`; the other ten predicates are `true`. This is the primary result. Failed predicate: measurement 5, strict queue, `same_base` and `both_clean`, both evaluated at 2026-12-05T20:05:37.404Z.

**Deviation 2: two harness defects produced the two false predicates.** The harness was then continued past measurement 5 (ledger `intents.continue_past` is `[5]`) so that measurements 6 and 7 could run. The manager ruled that the preregistered score stands ([ruling receipt](https://github.com/tailrocks/velnor-new/issues/3421#issuecomment-7445537816)).

1. `same_base` required a `fetch_ref` event in the opening RECORDs. The workflow emits `fetch_ref` only when the proposal branch already exists, so a fresh proposal never has one. The recorded receipts show the tips were identical: `strict.tip-a` read 2026-12-05T19:16:25.293Z and `strict.tip-b` read 19:30:18.550Z both name `661b463e51a95d2deadbb6cf31ea78fc0abee92f` (`raw/strict.json`).
2. `both_clean` was scored from a snapshot taken when the harness's wait ended. The wait (`strict:both-clean`, 738 seconds from 19:31:57Z) ended by its own rule, 660 seconds after the required checks of both heads completed (the last at about 19:33:15Z), with `ended_by` "660 seconds passed after the required checks of both heads completed without both CLEAN". By then the lab's non-required `CI` checks were still running, and GitHub reports that as `UNSTABLE`. The polls read `UNSTABLE` for both pull requests until the end and the snapshots at 19:44:16.293Z and 19:44:18.050Z read `UNSTABLE`. On strict-a's head the last non-required check, `Cache`, completed at 19:44:22Z, six seconds after the first snapshot; `rust-root` completed 19:40:35Z, `rust-lab` and `Cache maintenance` 19:41:53Z, `Required` 19:43:42Z. The `strict-a-merge` run read the pull request four times at about 19:49Z (job started 19:49:24Z) and every read was `CLEAN`, then merged it directly. No receipt shows `CLEAN` for strict-b before strict-a merged.

The harness deviations and restarts are listed under Deviations below. The secondary analysis is separate and does not change this result.

### Measurement 6: FAIL

Receipts: `raw/owned.json`. Pull request 434 was opened with auto-merge enabled and all three required checks green (completed 20:10:21Z, 20:16:35Z, 20:16:41Z). The 29 GraphQL samples from 20:16:54Z to 20:26:43Z all read `OPEN`, `BLOCKED`, `reviewDecision` `null`, unmerged. So the pull request stayed unmerged and `BLOCKED` for the whole window, but GraphQL never reported `REVIEW_REQUIRED`. After the owner's approval (20:28:27Z) the read at 20:43:30Z shows `mergeStateStatus` `CLEAN` and `reviewDecision` `null`; the review list shows the approval. After the later push (head `286d72c8`) the read at 20:59:21Z shows `BLOCKED`, `reviewDecision` `null`, and the approval review reads `DISMISSED`. The state moved BLOCKED, CLEAN, BLOCKED as the plan intends, but through `mergeStateStatus` and the reviews API, not through `reviewDecision`.

Failed predicates, evaluated at 2026-12-05T20:59:28.080Z:

- `owned_blocked_for_window`: requires `reviewDecision` `REVIEW_REQUIRED`; observed `null` in every sample.
- `owned_approved`: requires `APPROVED`; observed `null`.
- `owned_stale_dismissed`: requires `REVIEW_REQUIRED` on the new head; observed `null` (the review did read `DISMISSED`).
- `neg_pull_request_created`: false. The negative control was not run: its pull request was never created because the harness's `git push` failed (Deviation 4), so the plan's second code-owner control has no observation.

`owned_opened_enabled`, `owned_checks_green` and `owned_request_disabled` passed. The two waits `owned:approval-visible` and `owned:dismissal-visible` ended by their not-preregistered 900 second propagation bound after 82 and 83 polls. They were waiting for `reviewDecision` values that never appeared; the bound did not cause the failure, because the 29 window samples and the post-approval read fail the predicates without it.

### Measurement 7

Not run: `Measurement 6 failed (code-owner controls); this measurement was not run.` Nothing about the direct-push controls is observed in this trial.

## Cleanup

Receipts: `raw/cleanup.json`, `raw/lab-after.json`.

- Runs: every recorded run and every run on a recorded head is terminal. Cancellations in the first cleanup pass (`cleanup.cancel.47561815578` at 20:06:17Z and `cleanup.cancel.47561907125` at 20:06:53Z, both exit 0) are in the same command log.
- Pull requests: 430 to 433 merged; 434 was closed unmerged.
- Ruleset 28823919 was deleted before its protected ref; then `velnor/formula/owned` and `tap-experiment` were deleted (the other proposal branches were deleted by the lab's `delete_branch_on_merge`). Matching-refs is empty for every recorded branch. A read after cleanup shows no `tap-experiment` or `velnor/formula/*` branch.
- `allow_auto_merge` was restored to `false`. The before and after projections (settings, Actions permissions, ruleset identities and normalized policies, open pull requests, experiment refs) are equal (`projections_equal` true); the four original rulesets and the six open pull requests, including 429, are unchanged.
- The three workflow files remain on lab `main` for the later `t20` task.

A scan of the archive finds no credentials. The two hits are the credential regex's own source in `harness/lib.ts` and the text `/path/to/private/scratch` in a lab pull request body inside `raw/preflight.json`.

## Waits and bounds

Every wait record in the raw files has `name`, `measures`, `started_at`, `ended_at`, `waited_seconds`, `outcome`, `bound_seconds`, `bound_status`, `polls` and `ended_by`. What each wait measures:

- `dispatch-run:*`: seconds from the start of polling after the accepted dispatch until the dispatched run reports `completed`. It includes hosted-runner queueing.
- `*:checks`: seconds until the named required check runs on the proposal head report `completed`, including queueing.
- `*:merge`: seconds until the pull request reports merged, or until 660 seconds after the last required check completed (the plan's 600 second window plus 60 seconds of observation margin). The verdict predicates use `merged_at`, not the observation time.
- `strict:both-clean`: seconds until both pull requests report `CLEAN`, or until 660 seconds after the required checks of both heads completed. This is the rule that ended early (Deviation 2).
- `owned:window`: the plan's 600 second wall-clock window, not a queue wait.
- `*-visible`: seconds until GitHub's API shows an expected state; propagation, not queueing.

Hosted-runner queueing is not a measurement. The longest job queue time was 52.5 minutes (`raw/queue-times.json`, jobs `started_at` minus `created_at`); no wait field is derived from it. Per-wait bounds are not preregistered and were chosen for this trial: 21600 seconds for queue-dependent waits (never reached; the longest, `fresh:merge`, was 2126 seconds), 900 seconds for propagation waits (reached twice, in measurement 6, as described above), and 1500 seconds for the `owned:window` wait (not reached; it took 590 seconds); the watchdog's 120 minute stale-heartbeat limit never fired. The raw poll logs (about 11 MB) are not archived; each wait record keeps its start, end and poll count.

## Deviations

1. **Negative-control runner label.** The plan names `ubuntu-24.04` only for the two existing check workflows (plan.md line 71) and does not name the replacement workflow's runner label or bytes. The harness's replacement workflow uses `runs-on: ubuntu-26.04` instead of `ubuntu-24.04`, because new workflows must not use `ubuntu-24.04`. The first draft (`ubuntu-latest`, commit `bde8145f99`) was changed at about 17:56Z; the harness was stopped and resumed at 17:57Z while the ledger held only `preflight`, `arm`, `m1`, `post:fresh` and `done:fresh`. The workflow was never used, because the negative control did not run. The label cannot change a measured outcome: the control asserts code-owner and check behavior, not the runner image. Restart evidence: one `dispatch.fresh` receipt (17:26:11.073Z), ledger `intents` holds only `post:fresh`, `created.runs` held only 47547828896, and the lab's run list for `tap-experiment.yml` shows that single new run.
2. **Continue past measurement 5.** See above. Ledger: `intents.continue_past` `[5]`, `intents.deviations[1]`. The harness had finished measurement 5, marked 6 and 7 `not_run` and begun cleanup (it had only cancelled runs) when I stopped it with SIGTERM at about 20:08Z. The ledger before the edit is `derived/ledger-before-continue.json`; the edit set `continue_past`, added the deviation text and removed the cached `queue-times` step. The raw files `owned.json`, `direct.json` and `queue-times.json` written by that aborted pass were overwritten by the resumed run. Under the plan, measurements after a failure are not run only when the failure prevents them; this one did not.
3. **Two process restarts.** SIGTERM at 17:56Z (Deviation 1) and at 20:08Z (Deviation 2). The harness resumes from the ledger and never re-dispatches: a dispatch with a recorded intent but no receipt stops the harness.
4. **Negative-control push failed (harness defect).** `neg.push` exited 128 (`raw/owned.json`, tag `neg.push`): the git credential helper `gh auth git-credential` ran with the clone as its working directory, where `mise.toml` is not trusted (`mise ERROR ... not trusted`), so no credentials were supplied. The harness then tried to create the pull request, which failed with HTTP 422 (`neg.create-pr`). No lab resource was created by this step.
5. **Trial 3 lessons applied.** Harness output is byte-exact in `raw/`; the only re-derivation is in `derived/`. Every predicate carries `evaluated_at`, its rule and its source receipts. No claim here lacks a receipt.

## Secondary analysis (not preregistered)

This section does not change the verdict. It re-reads two of the measurement 5 predicates from the receipts and from live read-only reads at 2026-12-05T21:02:32Z (`derived/strict-rederivation.json`, produced by `harness/rederive-strict.ts`).

- `same_base`: true. Both tips are `661b463e51a95d2deadbb6cf31ea78fc0abee92f`, and each opening commit (strict-a `d8014a94e7ed47a05d0819881e1f41bf8e6830f9`, strict-b `fd7f5ce8a2b73c3be69847d6007415e0e3346d29`) has that tip as its only parent.
- `both_clean`: established for strict-a only. Its four pre-merge reads were `CLEAN`. For strict-b, the lab's non-required `CI` checks on its old head were still running when strict-a merged at 19:49:43Z (some completed later with conclusion `cancelled`), so nothing shows `CLEAN` for strict-b and a derivation from check completions returns false.
- The other measurement 5 predicates are true in `raw/strict.json`: strict-a merged directly with one parent equal to the base tip, strict-b was rebuilt with a lease equal to its old head onto the strict-a merge commit, its fresh checks passed with auto-merge enabled while pending, and it merged without a person updating either branch.

## Fix tasks for the harness before the next trial

1. `evalStrict` `same_base` must compare the recorded tip reads and the parent of each opening commit, not a `fetch_ref` event that a fresh proposal never emits.
2. The `strict:both-clean` wait must not end before both pull requests read `CLEAN` just because the required checks are done. Wait for `CLEAN` (or for non-required checks to settle) under the stated bound, and record a `CLEAN` read for each pull request before the strict-a merge dispatch.
3. The negative-control and owner-push git steps must not depend on `mise` in the clone's directory (use a working directory outside it, or an environment-supplied header as the workflow does), and must stop at a failed push instead of creating the pull request.
4. The preregistered predicates for code-owner review use GraphQL `reviewDecision` values `REVIEW_REQUIRED` and `APPROVED`. GitHub reports `null` for a review required by a ruleset. The plan needs an owner decision on the observable (`mergeStateStatus` and the reviews API) before the next trial; this is a plan issue, not a harness defect.
5. The harness should have a recorded way to continue past a failure caused by a harness defect, so that no ledger edit is needed.

Failed predicates: measurement 5 (`same_base`, `both_clean`) and measurement 6 (`owned_blocked_for_window`, `owned_approved`, `owned_stale_dismissed`, `neg_pull_request_created`). Measurement 7 was not run.

### Raw summary defect and corrected summary

`raw/summary.json` is unchanged and wrong in three ways, all harness defects tracked in [issue 3486](https://github.com/tailrocks/velnor-new/issues/3486): its `measurements` list omits measurements 2 and 8, `failed_measurement` is 6 although measurement 5 failed first, and its measurement 6 reason names the expired `owned:approval-visible` wait, which did not cause the failure (the predicates above fail without it). `derived/summary-corrected.json` lists every measurement in the Results table and the failed predicates of measurements 5 and 6, derived from the raw per-measurement files.

## Verification status

`verify.ts` does not verify this archive (it was built for the trial-1 layout; see trial 3). A verifier for a real trial is the work of [issue 3373](https://github.com/tailrocks/velnor-new/issues/3373), and `verify.ts` is unchanged in this pull request. The evidence for this FAIL is the receipts in `raw/`, `derived/` and the read-only API reads described above.

Verdict: FAIL
