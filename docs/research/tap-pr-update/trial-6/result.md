# Tap pull-request experiment: sixth trial

Verdict: PASS

The sixth trial ran the preregistered plan ([../plan.md](../plan.md)) once, as merged at `e2702da556` (Amendment 2, [amendments.md](amendments.md)), with the harness in [../trial-5/harness/](../trial-5/harness/) at the same commit, against `tailrocks/velnor-lab` at `main` `0b1ad71c` (velnor-lab pull request 446). The plan and the harness were not changed during the trial. Cleanup was armed before the first write, and the watchdog was running. Measurements 1 to 8 pass. `raw/` is exactly what the harness wrote (`raw/summary.json` is the primary result). The trial ran from 2026-12-10T14:02Z to 15:51Z.

## Results

| Measurement | Evidence | Result |
| --- | --- | --- |
| 1. Lab state and ruleset | `preflight.json`, `cleanup-armed.json`, `collision-recheck.json`, `ruleset.json`, `branch-rules.json` | pass. Ruleset 29199078. |
| 2. Dispatch contract | `dispatch.json` | pass. |
| 3. Fresh proposal | `fresh.json` | pass. Pull request 447 merged by the App (13 of 13 predicates). |
| 4. Re-proposal | `rerun.json` | pass. Pull request 448 (22 of 22). |
| 5. Strict queue | `strict.json` | pass. Pull requests 449 (merged directly) and 450 (rebuilt, merged) (14 of 14). |
| 6. Code-owner controls | `owned.json` | pass. Pull request 451 (owned phases) and 452 (negative control) (42 of 42). |
| 7. Direct-push controls | `direct.json` | pass. Both pushes rejected by the `pull_request` rule of ruleset 29199078 (6 of 6). |
| 8. Cleanup | `cleanup.json`, `lab-after.json` | pass. Settings projections equal. |

No wait bound expired: every recorded wait is `satisfied`, and `summary.json` lists no expired wait. The largest job queue time was 10.7 minutes (`queue-times.json`).

## Measurement 6: the negative control under Amendment 2

The owner pushed `velnor/formula/negative-control` at `50221cd0c1715db25e4a949fb10c75ce8d285b5b`, and a readback showed that head before the dispatch. The dispatched run only validated the branch and opened pull request 452 as the App `tailrocks-lab-tap-bot[bot]`. Before the merge, the timeline read had `mergeStateStatus` `BLOCKED`, a code-owner review request for `donbeave`, and no approval, while the replaced `Formula checks` verifier had run and was green. The owner's `gh pr merge --squash --admin --match-head-commit` then merged it (merge commit `057a932b273051128dcf74b403887df109057b09`, `merged_by` `donbeave`). All 19 `neg_*` predicates are true.

The App authored the pull request and the owner pushed its branch, so this trial shows the code-owner rule applies to a pull request that a non-owner, non-administrator App authored. It does not separate the author rule from the pusher rule; trial 7 would, and needs the Workflows grant of [issue 3564](https://github.com/tailrocks/velnor-new/issues/3564), an owner decision.

## Cleanup

`cleanup.json` and `lab-after.json` read `pass`, with equal before and after settings projections. Checked directly after the run: the `tap-experiment` ruleset is gone (the lab has `lab-zigbuild-tags`, `protect-main`, `protect-tags` and `release-tags-probe`), no `tap-experiment` or `velnor/formula/*` branch exists (exact `matching-refs` listings are empty), `allow_auto_merge` is `false`, and pull request 451 is closed unmerged. Pull requests 447 to 450 and 452 are merged. The open pull requests 366 and 445 are not the experiment's and were not touched. The three experiment workflow files remain on lab `main` until `t20` removes them.

## Runs and resources

Pull requests: 447 fresh (merged `a06d4e7ea07d6c75b8e6bb6f4efbf07dd3d837d6`), 448 rerun (merged), 449 strict-a (merged `ac0f35c9f4bc6fff823e751aadfec5cd1bf240a6`), 450 strict-b (rebuilt, head `5baa2ea3adbbf1f5a840ee48f771dd1acd914eea`, merged), 451 owned (closed by cleanup), 452 negative control (administrator merge). IDs are in `raw/ids.env`.

## Redaction

The recorded stdout of `preflight.user` and `preflight.owner-scopes` in `raw/preflight.json` held the owner's full GitHub profile and the full response headers, which the private-names guard rejects. They were reduced to the fields the verdict reads: `login` and `id` for `preflight.user`, and the status line and the `X-OAuth-Scopes` header for `preflight.owner-scopes`. No predicate reads the rest of the profile. The record structure is unchanged, and `verify.ts` printed `evidence ok PASS` again after the reduction.

## Files

`raw/` holds the evidence the harness wrote. Responses that carry a commit signature contain the public `-----BEGIN PGP SIGNATURE-----` block that GitHub returns for a verified commit; no token or private key is stored. The harness writes no `derived/` directory, so none is published.
