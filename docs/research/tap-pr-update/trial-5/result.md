# Tap pull-request experiment: fifth trial

Verdict: FAIL

The fifth trial ran the preregistered plan ([plan.md](../plan.md)) once, with the harness in [harness/](harness/) as merged at `ba91659e15` (amendments in [amendments.md](amendments.md)). The plan and the harness were not changed during the trial. Measurements 1 to 5 pass. Measurement 6 fails at the negative control. Measurement 7 was not run. Cleanup passed. `raw/` is exactly what the harness wrote (`raw/summary.json` is the primary result).

## Results

| Measurement | Evidence | Result |
| --- | --- | --- |
| 1. Lab state and ruleset | `ruleset.json`, `branch-rules.json` | pass. Ruleset 28884670. |
| 2. Dispatch contract | `dispatch.json` | pass. |
| 3. Fresh proposal | `fresh.json` | pass. Pull request 436. |
| 4. Re-proposal | `rerun.json` | pass. Pull request 437. |
| 5. Strict queue | `strict.json` | pass. Pull requests 438 and 439. |
| 6. Code-owner controls | `owned.json` | **FAIL**: `neg_blocked_no_approval`, `neg_admin_merged`, `measurement_complete`. |
| 7. Direct-push controls | `direct.json` | not run (names measurement 6). |
| 8. Cleanup | `cleanup.json`, `lab-after.json` | pass. Settings projections equal. |

No wait bound expired (`summary.json`, `expired_waits` is empty for every measurement).

## Measurement 6: the failing predicates

All 21 predicates of the three owned phases pass (block window, owner approval bound to `H1`, dismissal after the push, block again on `H3`), as do `lists_readable`, `neg_git_steps_succeeded`, `neg_pull_request_created`, `neg_replaced_verifier_ran`, `neg_other_latest_success`, `neg_required_checks_success`, `neg_no_newer_pending_or_failed`, `neg_base_is_tap_experiment`, `neg_head_is_local_commit` and `neg_based_on_tip`. Three predicates are false, all evaluated at 2026-12-07T00:04:13Z:

- `neg_blocked_no_approval`: the plan requires the negative control pull request 441 (head `9b7bad92a614b2e70a9821e11a692dc824efb2ae`) to read `mergeStateStatus` `BLOCKED` before the administrator merge. The timeline read `neg.graphql` (2026-12-07T00:04:06Z) returned `OPEN`, the expected head, `mergeStateStatus` `UNSTABLE`, an empty `reviewRequests`, and `autoMergeRequest` null. The reviews read returned no review. The pull request was authored by the owner (`donbeave`), who holds the administrator bypass of the ruleset, so no code-owner review was requested from the owner. The raw reads are in `raw/owned.json` under `commands` (tags `neg.graphql`, `neg.reviews`) and in the harness command log.
- `neg_admin_merged`: false because the harness did not reach the merge. Its inputs `neg.admin-merge` and `neg.after-merge.pr` are `missing`. Pull request 441 was closed unmerged by cleanup.
- `measurement_complete`: false, "the negative control did not reach its administrator merge".

The plan's measurement 6 requires the `BLOCKED` read before the merge; the plan was not changed, so the score stands. The `UNSTABLE` read is the observation to carry into the owner task that the decision rule calls for.

## Cleanup

`cleanup.json` and `lab-after.json` read `pass`, with equal before and after settings projections. Checked directly after the run: the `tap-experiment` ruleset is gone (the lab has `lab-zigbuild-tags`, `protect-main`, `protect-tags` and `release-tags-probe`), no `tap-experiment` or `velnor/formula/*` branch exists, `allow_auto_merge` is `false`, and pull requests 440 (owned) and 441 (negative control) are closed and not merged. The open pull requests 366 and 376 to 379 are not the experiment's and were not touched.

## Runs and resources

Pull requests: 436 fresh (merged `9c72bf16408f3868f5dee9d7997c7abf872a037f`), 437 rerun (merged), 438 strict-a (merged `177eeaa060a8aa6ed3b8c2d32bc74540f7960333`), 439 strict-b (rebuilt, head `463c732d1ed19a42f2e2fd60cf982fef2dd09004`, merged), 440 owned (closed by cleanup), 441 negative control (closed by cleanup). IDs are in `raw/ids.env`.

## Files

`raw/` holds the evidence the harness wrote. The harness writes no `derived/` directory, so none is published.
