# Tap pull-request experiment: third trial

The third trial ran the preregistered plan ([plan.md](../plan.md)) once, after the bounded `UNKNOWN` merge-state fix merged in the lab. It found a different failure from trial 2: the fresh proposal now passes every predicate, and the re-proposal fails on its third observation. Trials 1 and 2 are untouched (`../raw/` and `../trial-2/`).

## Fix and prerequisites

- Fix: [velnor-lab pull request 422](https://github.com/tailrocks/velnor-lab/pull/422), `fix: wait for determinate proposal merge state`, merged 2026-11-30T08:13:08Z as `85f49536838c971ce26a577f734e4dc3b2ffc087`. It closed [velnor-lab issue 421](https://github.com/tailrocks/velnor-lab/issues/421). Lab `main` was at that commit when the trial started, and its `tap-experiment.yml` contains the seven-attempt `UNKNOWN` retry.
- Setup: `tap-experiment.yml`, `tap-experiment-check.yml` and `tap-experiment-other.yml` were on lab `main`. The check and other workflow blobs equal the ones recorded for trial 2, and `SETUP_SHA` is `5225112d5038a4b896c9d3d20deca59fd3c4fa20`.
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
- Observation c ([run 47487213050](https://github.com/tailrocks/velnor-lab/actions/runs/47487213050)): in `RECORD.events` the auto-merge request was disabled and read back as absent before the push, the lease SHA equalled a's head, and the force push succeeded (`2c83c1a` to `ba253cfbfc0005d4a9300bcf53b4912c35342cd3`). The run then failed with `pull request readback was absent, malformed, or bound to a different state`. The first pull-request read after the push still reported `headRefOid` `2c83c1a`, so GitHub had not yet moved the pull-request head to the pushed commit, and the workflow's single post-push guard read rejected it. `RECORD` reports `path=none`, no `commitHeadline`, no `expectedHeadOid`, and no auto-merge request was enabled on the new head. `Other required` on the new head then failed its handshake, the pull request stayed open with the old title `experiment rerun hold`, and it never merged.

The `UNKNOWN` fix did its job; the new failure is a separate race in the lab workflow between a force push and the first pull-request read. This archive does not contain a fix for it.

Failed predicate: measurement 4, re-proposal, observation c (the pull request must update to the new head, enable auto-merge on it, merge, and squash as `experiment rerun three`). Measurements 5 through 7 were not run because measurement 4 failed; each is recorded as `not_run` naming it.

## Cleanup

Cleanup ran once after the failure, in the preregistered order, on the recorded resources only.

- Runs: all 13 recorded runs are terminal. The one still-queued `Rust CI` run of pull request 424 was cancelled.
- Pull requests: 424 was closed unmerged; 423 had merged and its head branch was deleted by the lab's `delete_branch_on_merge`.
- Ruleset 28801724 was deleted before its protected ref; then `tap-experiment` and `velnor/formula/rerun` were deleted. `matching-refs` is empty for every recorded branch.
- `allow_auto_merge` was restored to `false`. The before and after projections (settings, Actions permissions, ruleset identities and policies, open pull requests) are equal, and the four original rulesets and five original open pull requests are unchanged.
- The three workflow files remain on lab `main` for the later `t20` task.

A scan of `raw/` finds no credentials. The strings `AUTHORIZATION: basic ***` and `x-access-token` that appear in saved job logs are the Actions-masked value and the workflow source text.

## Deviation: runner queueing

This is a deviation from a smooth run, not a measurement result. GitHub-hosted `ubuntu-24.04` jobs of the experiment workflows queued for between 7 and 73 minutes before starting (`raw/queue-times.json`; the pull-request check runs of pull request 423 waited about 73 minutes). The plan sets no numeric bound for runner queueing, only that an expired wait or missing check is a failure. A per-wait bound of 180 minutes was chosen during the run; it is not preregistered and was chosen because of this queueing. It was never reached (longest queue 72.8 minutes), so it did not decide any outcome.

The `ids.env` keys follow the plan. `RERUN_RUN_C` is the third rerun dispatch, the failing run. `FIRST_RUN` and `FRESH_RUN` are the same run. `RULESET_ID` is the ruleset this trial created.

Verdict: FAIL
