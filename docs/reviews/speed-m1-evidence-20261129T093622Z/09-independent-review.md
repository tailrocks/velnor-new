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

Final-diff review of commit 097f0d737c2bd00f960b394266e8b6caf5d60b11 only: PASS. Checked on 2026-11-29 from about 11:35Z to 11:58Z, read-only, on commit 097f0d737c2bd00f960b394266e8b6caf5d60b11 (parent 7509a3b8eddde6986f02f59dc07178bf60c6095c; the diff holds only the ten Markdown files of this report). The 12 corrections above were verified. Re-run against REST: the verdict column reproduces for all 60 rows (PASS 2, FAIL 17, older only 18, none 23), the three cohort medians and the queue medians reproduce from the per-PR rows of 04, the redaction scan has no hit, no link points at an unpublished head, and the new review permalinks resolve. Not re-run by the reviewer: the docs verification suite. The final attestation (verdict, reviewed head SHA, time) is in the pull request body.

## Correction round 2 (2026-11-29, about 12:30Z to 13:10Z)

Eight corrections to dated figures and claims, applied after the final-diff review and recomputed from REST and GraphQL data, not copied from the owner's figures. The owner's figures for items 1 to 3 reproduce exactly. The tracked Markdown is the only change; no build or test ran.

### Reviewed commit and published commit

| Item | Reviewed | Published |
| --- | --- | --- |
| Commit | `097f0d737c2bd00f960b394266e8b6caf5d60b11` | `56e5251146e01e46e98cf385da54bf1b6a4e0fd9` |
| Base | `7509a3b8eddde6986f02f59dc07178bf60c6095c` | `a668a127a09442e6bf3a06efecc4a02f23131359` (6 commits after the reviewed base; the branch was rebased without conflicts) |
| Report blobs | 5 of 10 identical to the published blobs: 02, 05, 06, 08 and README | 5 differ: 01, 03, 04, 07 and 09 |

`git diff 097f0d73 56e52511 -- docs/reviews/speed-m1-evidence-20261129T093622Z` shows 6 changed lines in those 5 files: the three optional wording changes of the final-diff review (the full prior-audit SHA in 01, and the "first draft" wording in 03, 04 and 07), the "Collector note:" prefix in the limits of this file, and the final-diff review line. The whole-tree diff of the two commits has 28 files because the base moved; the pull request still changes only the 10 report files.

Comparison gap. The independent reviewer read `097f0d73`, not `56e52511`. The reviewer did not see the 5 changed files in their published form, and did not re-run the redaction scan, the link check or the docs checks on them. The 6 changed lines were inserted from the reviewer's own suggested text, which limits the gap, but no independent check confirms that. The correction commit that adds this section changed more files, and it has no independent review yet. Its attestation is in the pull request body and reads "pending fresh independent review".

### Corrections

| # | Correction | Old | New | Method |
| --- | --- | --- | --- | --- |
| 1 | `Required` at the 10:20:00Z cutoff, 60 heads | 50 success, 10 failure | 48 success, 11 failure, 1 with no completed run | Latest `Required` run per head completed at or before the cutoff ([07](07-ci-required-and-blockers.md)) |
| 2 | Created to first green `Required` on the final head, median in minutes | 126, 173, 35 | 134.87 repo-wide, 193.83 initiative, 48.07 other | Mean of the two middle values for an even n; the old values were the lower middle value ([04](04-landings-and-timing.md)) |
| 3 | Created to first PASS verdict at the final head, initiative median | 244 | 266.19 | Same rule; 8 PRs with more than 100 reviews read page by page |
| 4 | Queue timing | admission inferred from the first `merge_group` run | direct `AddedToMergeQueueEvent` and `RemovedFromMergeQueueEvent` data; first and final admission | GraphQL `timelineItems` of the 76 merged PRs and the 60 open PRs ([04](04-landings-and-timing.md)) |
| 5 | Missing reuse log | "No step logs a reuse of the queue's verdict" | step list and job log of the `rust` job searched; text of a reuse unknown (round 3 below: the planner job logged it) | Job log of the push run read about 12:40Z ([04](04-landings-and-timing.md)) |
| 6 | Decayed process CPU | "a lower bound of instantaneous demand" | retrospective average, not a bound | macOS `ps` manual ([08](08-mac-host-and-runner.md)) |
| 7 | Allocated swap | "swap 97 to 98 percent used" | allocated swap capacity in use, not evidence of paging | `sysctl vm.swapusage` total changed after the snapshot ([08](08-mac-host-and-runner.md)) |
| 8 | Overbroad branch and local claims | heads "unpublished", 123 refs with "no PR found" | 2 of 19 heads are not on GitHub; 53 of 123 refs have a PR by commit lookup, 72 with the PR-head join of correction round 3; the row label is now "no PR in the report's lookup window" | REST `commits/<sha>` and `commits/<tip>/pulls` ([05](05-branches.md), [06](06-worktrees-and-staged-patches.md)) |

Also carried forward and re-read: the holds on [#3207](https://github.com/tailrocks/velnor-new/issues/3207) and [#574](https://github.com/tailrocks/velnor-new/issues/574), and both staged indexes ([07](07-ci-required-and-blockers.md)). The `docs/reviews/` placement is kept; see the Publication note in the [README](README.md).

Limits of this round. The queue and check data of the 76 merged PRs are post-snapshot reads of immutable history. The lookups for items 5 to 8 and the holds were made about 12:35Z to 13:05Z, after the snapshot, and each is labelled with its read time. The PASS columns of the repo-wide and other cohorts were not recomputed. The "Created to merge" medians were recomputed from the PR timestamps and reproduce (178.46, 272.75 and 93.53 minutes).

## Correction round 3 (2026-11-29, about 14:00Z to 14:40Z)

Corrections to dated evidence after the independent review of `afbb28aabcd4efef06060bbaa4e8c6731dcf8073`, applied as a new commit. Each was read again from GitHub REST, GraphQL or a job log, read-only; no build or test ran. The independent review of the head that carries this round is pending and is recorded in the pull request body, not in these bytes.

| # | Item | Old | New | Evidence |
| --- | --- | --- | --- | --- |
| 1 | Latest `Required` failure of [#3302](https://github.com/tailrocks/velnor-new/pull/3302) before the 10:20:00Z cutoff | failure at 10:03:05Z, from run 46250362779 ([03](03-open-pull-requests.md), [07](07-ci-required-and-blockers.md)) | failure at 10:12:32Z, [job 141309440725](https://github.com/tailrocks/velnor-new/actions/runs/46250478060/job/141309440725), attempt 1 of run 46250478060 (attempt 2 succeeded at 10:21:48Z) | REST `actions/runs/46250478060/attempts/1/jobs`; the earlier failure of a different run is kept as history |
| 2 | Reuse log of the push planner | no log line records a reuse | [rust-plan job 141302616052](https://github.com/tailrocks/velnor-new/actions/runs/46248992328/job/141302616052) logged at 09:46:05.5084527Z: `a merge_group run of ci.yml already passed on d32228b3a9150331eef1e13e19ebb9f488eb5d05; skipping the checks`. The `rust` job still ran ([04](04-landings-and-timing.md)) | job log, escape sequences removed, step 8 `velnor-ci merge-group-passed` |
| 3 | Branch class G | "no PR found" for 123 refs, 53 tied to a PR | 72 tied to a PR (22 by exact head of a PR closed without merge, including [#3208](https://github.com/tailrocks/velnor-new/pull/3208)); 62 in the 2026-11-26 retention list by name; the #3207 hold and both staged indexes recorded ([05](05-branches.md)) | GraphQL `pullRequests` of all states (2,038), REST `commits/<tip>/pulls`, REST `issues/comments` |
| 4 | Timing precision | first admission median printed 10.62 | 10.63 (exact 10.625); one rounding rule, and the table-cell note says "Created to merge" cells are rounded and admission cells truncated ([04](04-landings-and-timing.md)) | review nits 7 and 8 |
| 5 | Open items of the review | listed in the pull request body | applied in the files: publication base ([01](01-snapshot-and-method.md)); [#3143](https://github.com/tailrocks/velnor-new/issues/3143) closed at the snapshot and reopened at 12:58:57Z ([04](04-landings-and-timing.md), [README](README.md)); [#3324](https://github.com/tailrocks/velnor-new/pull/3324) had no completed `Required` run at the cutoff ([07](07-ci-required-and-blockers.md)); "no PR in the report's lookup window" with the later lookup per ref ([05](05-branches.md)); the redaction and history scans were not re-run for the corrected head ([01](01-snapshot-and-method.md)) | review findings 1 to 5 |

Still open: the start of the final-diff review window (11:35Z) is before the committer date of `097f0d73` (11:43:29Z); the window stays as recorded above and is unverified.
