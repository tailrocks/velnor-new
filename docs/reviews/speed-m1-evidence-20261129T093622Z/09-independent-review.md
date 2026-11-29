# Independent review record

This file records the first independent review of this report and how each issue was resolved. The final attestation (verdict, reviewed head SHA, time) goes in the pull request body, not in these tracked bytes.

## Scope of the review

- Reviewed: the ten Markdown files of the first draft, commit `f2d409d653` (based on `1e6db46c7d`), branch `docs/speed-m1-evidence-20261129T1018`, at the first draft's path `docs/audits/speed-m1/20261129T093622Z/`.
- When: 2026-11-29 about 10:55Z to 11:20Z.
- How: read-only. REST `gh api` GET calls, local read-only git and the request file. No fetch, no edit, no post.
- Checked: redaction, coverage against the request, status and SHA attribution of all 60 open-PR rows and all 77 landings (live REST at 11:03Z, plus about 25 spot-checked rows in files 02, 03, 04, 05 and 07), runner claims, links (735 commit links, 587 issue links, 570 pull links, 75 Actions links, 3 milestone links, 1 blob link; 68 job permalinks, 12 review permalinks, 2 issue-comment permalinks and 376 unique commit SHAs checked live), labelling and path.
- Result of that review: `CHANGES_REQUIRED`. Redaction was clean, relative links resolved and all 77 landings were exact. Two kinds of error remained: exact-head verdicts that existed before the 10:20Z cutoff but were reported as absent, and internal contradictions or figures that did not reproduce.

## Issues and resolutions

| # | Issue | Resolution in this version |
| --- | --- | --- |
| 1 | Nine exact-head FAIL verdicts posted before 10:20Z were reported as absent ([#3033](https://github.com/tailrocks/velnor-new/pull/3033), [#3313](https://github.com/tailrocks/velnor-new/pull/3313), [#3250](https://github.com/tailrocks/velnor-new/pull/3250), [#3253](https://github.com/tailrocks/velnor-new/pull/3253), [#3264](https://github.com/tailrocks/velnor-new/pull/3264), [#3267](https://github.com/tailrocks/velnor-new/pull/3267), [#3296](https://github.com/tailrocks/velnor-new/pull/3296), [#3304](https://github.com/tailrocks/velnor-new/pull/3304), [#3312](https://github.com/tailrocks/velnor-new/pull/3312)). The collector read verdicts at 09:41Z to 09:44Z and refreshed only 13 heads. | The verdict column of [03](03-open-pull-requests.md) was rebuilt for the 10:20:00Z cutoff from REST `pulls/<n>/reviews` (method at the top of that file). Result: PASS 2, FAIL 17, older verdict only 18, none 23 (was PASS 3, FAIL 8, 21, 28). [#3302](https://github.com/tailrocks/velnor-new/pull/3302) moved out of PASS because its PASS was posted at 10:23:40Z, after the cutoff. The counts in 03, 07 and the README, and the [#3033](https://github.com/tailrocks/velnor-new/pull/3033) and [#3313](https://github.com/tailrocks/velnor-new/pull/3313) blocker rows, were rewritten. |
| 2 | [07](07-ci-required-and-blockers.md) said neither [#3055](https://github.com/tailrocks/velnor-new/issues/3055) nor [#3077](https://github.com/tailrocks/velnor-new/issues/3077) is in milestone 10; both are. | Sentence corrected. |
| 3 | [01](01-snapshot-and-method.md) dated the merge of [#3255](https://github.com/tailrocks/velnor-new/pull/3255) at 07:17:25Z, which is the merge commit time. `merged_at` is 07:29:25Z. | Both times stated and labelled. |
| 4 | The cohort medians in [04](04-landings-and-timing.md) and the README (171, 251, 82 min) did not reproduce from the per-PR rows. | Recomputed from the 76 rows: 178.5, 273 and 93.5 min. The formula is printed in 04. The p90, max and queue columns reproduce. The two columns that need unpublished per-PR segments were not recomputed. |
| 5 | Three commit links in [06](06-worktrees-and-staged-patches.md) returned 404 because the heads are unpublished local commits. | The four links (lines for WT-04 twice, WT-08, WT-51) are plain text marked "unpublished local head, no link". |
| 6 | The zero-correlation claim for custom-runner jobs was worded for the whole repository but covered only `repository-checks.yml` jobs. | README conclusion 2, the coverage table and [08](08-mac-host-and-runner.md) state the scope: this repository, latest-attempt jobs of `repository-checks.yml`, 2 of 387 `ci.yml` runs read, other repositories not searched. |
| 7 | The load-invalidates-timing sentence was an inference without a label. README conclusions 3, 4 and 6 had no read time. | Sentence labelled as inferred, with the observed load next to it. Read times added to conclusions 3 to 6. |
| 8 | The report path conflicts with the evergreen documentation rule in `AGENTS.md` (line 57). | Moved with `git mv` to `docs/reviews/speed-m1-evidence-20261129T093622Z/`, where earlier dated audit evidence lives. Status line added at the top of the README. The README "Publication note" records the conflict. The report is not linked from any evergreen index. |
| 9 | The full 40-hex main SHA appeared only inside URLs. | Printed as text in [01](01-snapshot-and-method.md) and the README (`1e6db46c7d6863e39cff3b3bec1f320359b28d4f`, start and prior audit SHA as well). |
| 10 | Row [#3324](https://github.com/tailrocks/velnor-new/pull/3324) mixed a draft state read at 10:20:06Z with a Required run created at 10:20:37Z, after the PR was marked ready at 10:20:34Z. A local time had no zone. A window-edge run changed counts by one. | The row now says so. The runner file time is stated as 2026-11-28T22:37:20Z (05:37 local, UTC+07:00). [08](08-mac-host-and-runner.md) discloses the 247, 388, 494, 472, 462 and 426 recount against the 246, 387, 492, 470, 460 and 424 collected. |
| 11 | This record was a placeholder. | This file. |
| 12 | The commit had no `Co-Authored-By` trailer. | The version commit carries the trailer and the `Signed-off-by` trailer from `git commit -s`. |

Other review notes taken without a change: the benign pattern matches in the redaction scan (system directories, aliased home paths, the word "token" in a branch name, random temporary-directory suffixes) were checked by hand and kept. The `config.isolate_network` key in 08 is beyond the requested OrbStack fields and was kept as a harmless extra.

## Limits

- The review read no taskrock claim, queue, GraphQL project status or `mbx` data. The project status of [#3143](https://github.com/tailrocks/velnor-new/issues/3143) was not re-verified.
- The review did not re-sample the Mac (launchd, OrbStack, heartbeat, load). Those rows can be checked only against their own timestamps. The only local re-read was the staged-diff digest of the [#3165](https://github.com/tailrocks/velnor-new/issues/3165) worktree.
- Branch classes G (123 refs with unmerged patches) and D (4 patch-equivalent) were not recomputed. Classes A, C and E were spot-checked on 13 refs.
- The 10:20Z read could not be recreated, so the split between error and drift rests on review and commit timestamps.
- Collector note: the rebuilt verdict column assumes that the head in each row was the head at 10:20:00Z. For the 60 PRs, the `head_ref_force_pushed` events read at about 11:23Z show no force push between 10:20Z and 10:29Z, except that two rows ([#3324](https://github.com/tailrocks/velnor-new/pull/3324) and [#3325](https://github.com/tailrocks/velnor-new/pull/3325)) were opened at 10:18Z and had later commits at 10:23Z to 10:25Z. A plain push between 10:20Z and 10:25Z is not excluded.
- The docs verification (rumdl, alint, jactionlint, helper gates, secret scanners) was not re-run by the reviewer. It was run again for this version; see [01](01-snapshot-and-method.md).

Final-diff review: PASS. Checked on 2026-11-29 from about 11:35Z to 11:58Z, read-only, on commit 097f0d737c2bd00f960b394266e8b6caf5d60b11 (parent 7509a3b8eddde6986f02f59dc07178bf60c6095c; the diff holds only the ten Markdown files of this report). The 12 corrections above were verified. Re-run against REST: the verdict column reproduces for all 60 rows (PASS 2, FAIL 17, older only 18, none 23), the three cohort medians and the queue medians reproduce from the per-PR rows of 04, the redaction scan has no hit, no link points at an unpublished head, and the new review permalinks resolve. Not re-run by the reviewer: the docs verification suite. The final attestation (verdict, reviewed head SHA, time) is in the pull request body.
