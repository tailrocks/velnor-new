# Velnor Speed M1: progress after the corrective prompt

## Assessment

**The implementation agent has adopted useful corrections, and a new PR landed during this review. The main Speed M1 integrations remain blocked.** The next action should be a verified fix for the shared Nextest regression, alongside independent reviews and integration of unaffected candidates. Another general planning exercise is unnecessary.

The central risks are now specific: #3334 has no publicly identifiable fix candidate; two delivery chains intend to use release .122; the claimed machine-wide heavy-work limit has not been demonstrated; and the routing acceptance instructions contain contradictions. Address those directly while retaining the full verification and live-runner requirements.

This review read the supplied agent transcript, current GitHub metadata, exact source files, review records and selected Actions logs. It made no repository, PR, issue, Mac or deployment changes. Research and independent cross-review used the two requested models at the highest available effort. The accompanying forwarding prompt contains no model or effort instructions.

## Observation clocks and visible progress

The comparison baseline is November 29, 2026, **12:27 UTC / 19:27 ICT**. The initial new metadata snapshot started at **13:15:11 UTC / 20:15:11 ICT**, and the closing refresh started at **13:25:26 UTC / 20:25:26 ICT**. Targeted PR metadata confirmed the intervening merge. These are dated observations, not permanent merge approvals.

| Measure | Previous snapshot | New 13:15 snapshot | Closing 13:25 snapshot |
|---|---:|---:|---:|
| Main | `bd9e8270…` | `bd9e8270…` | `9df81297…` |
| Latest published tools release | .121 | .121 | .121 |
| Open repository PRs | 50 | 51 | 50 |
| Milestone items | 203 | 211 | 213 |
| Open milestone issues | 108 | 117 | 119 |
| Completed milestone issues | 80 | 79 | 79 |
| Not-planned issues | 15 | 15 | 15 |

There was no main-target merge between 12:27 and the initial 13:15 snapshot; 44 PRs had merged to main earlier that day. **#3345 then merged at 13:21:02 UTC / 20:21:02 ICT**, producing main `9df8129741439fde7589ab96f0b310e677b49d78`. It fixes the media type used to download Actions artifacts. The initial 50-to-51 open-PR change was two arrivals (#3345/#3346) and one unmerged closure (#3328 at 12:52:58); #3345's later merge returned the count to 50. Ten issues were created or moved into the milestone across the interval, while #3143 was reopened. This explains 108-to-119 open issues without treating tracker growth as a comparable measure of engineering effort. The closing count includes #3347 and #3348. The production helper was .119 on the pinned source read. [New main merge][3345] · [Unmerged closure](https://github.com/tailrocks/velnor-new/pull/3328) · [Merged PRs][merged] · [Milestone][milestone] · [Release][release] · [Production pin][pin]

The closing read also found #3263's restack newly published at `0a3012ee…`, with `mergeable=true` and state `unstable`, and #3346 retargeted to main at `c1871053…`. #3263's saved response still named the previous main SHA as its base, so verify its combined candidate against the new main before treating it as ready. The earlier candidate table below describes the initial read; do not assign duplicate restacks from it. #3334's named branch still held `bd9e8270…`, now behind main with no repair commits on that ref. #3335 remained at `afbb28aa…`.

There is verifiable progress:

- #3313 actually changed its minimum helper gate to .122 on `a0bca0f8…`, although its PR description still says .121.
- #3286 has a new repair candidate, and its narrower selected Rust tests and Required passed. Independent acceptance remains outstanding.
- #3335 published a correction commit, `afbb28aa…`, affecting nine report files. The placement thread was resolved using the scoped owner instruction.
- The routing decision was published, #3143 was reopened pending adoption, and routing/update work was filed as #3347/#3348.
- The transcript shows discovery of taskrock .5.2 alongside the older .2.1 on PATH. The released .5.2 source confirms the PR gate and queue operations the agent now proposes to use.

[#3313 source][3313-source] · [#3286 run][3286-run] · [Evidence correction][evidence-diff] · [Placement resolution][placement] · [Routing decision][routing] · [Taskrock gate][taskrock-parser]

These facts support continuing the current work with a targeted intervention. They do not demonstrate a new shipped helper, an installed Mac runner or completed reuse acceptance.

## 1. Give #3334 an active owner, a concrete candidate and first verification priority

The shared regression is strongly supported by the hosted evidence. The same two `nextest_repo_config` assertions failed in an earlier merge group, #3313's current combined candidate and #3033's current combined candidate. The affected Nextest configuration and contract-test files match between the earlier failed group and pinned main. The inspected main check was green, but its Rust job skipped Test and ran the standalone runner check; it did not execute the failing suite. This audit did not run a fresh local baseline reproduction. [Earlier failing group][old-failure] · [#3313 failing Rust job][3313-failure] · [#3033 failing Rust job][3033-failure] · [Main Rust job][main-rust]

| Candidate | Observed selected test result | Implication |
|---|---|---|
| #3313, source `a0bca0f8…` | 8,408 passed, two failed | Its future-gate edit exists, but Required is blocked by the shared assertions. |
| #3033, source `aea50044…` | 8,464 passed, two failed | The sandbox repair is not cleared for merge. |
| #3286, source `1855fdd4…` | 1,312 passed, zero failures | The regression does not block every Rust selection or every PR. |

At the read, #3334 had an In Progress claim reported in the transcript, an empty GitHub assignee list and a planning comment. Its published `feat/issue-3334` branch pointed exactly to main, and no fix PR was found. Another release owner also asked for its active fix PR/head. **This establishes an unpublished or missing deliverable, not an absent or idle worker.** Local work may exist. The goal coordinator must obtain the active owner's acknowledgement, worktree/head, actual current operation and next observable result. [Issue][3334] · [Planning record][3334-plan] · [Published branch][3334-branch] · [Release owner's request][release-coordination]

Give this repair the next expensive verification slot. If the claim holder is inactive or stuck, preserve the existing patch and use an explicit handoff. Resolve the configuration/contract mismatch with appropriate fail-before/pass-after proof and the selected gate. Do not weaken deadlines, disable the tests or attribute their assertion failures to overload. Land the fix once, then refresh and verify the dependent candidates.

## 2. Review and integrate unaffected work in parallel

The transcript's “ready except for the parent” trio is conditionally qualified, not ready to land on main:

| Root and child | Public state at the read | Required action |
|---|---|---|
| #3263 → #3281 | Child has PASS and green Required; root still conflicts with main | Publish and verify the intended restack, land the root, then refresh the child. |
| #3274 → #3282 | Same pattern | Repair and verify root before child integration. |
| #3295 → #3301 | Same pattern | Finish root restack and refresh candidate proof. |
| #2975 | Historical PASS and green check; current main-target branch conflicts | Complete the rebase/recheck condition attached to the older verdict. |
| #3318 and #3332 | Clean main-target branches, green Required, no unresolved threads, no submitted independent reviews | Good parallel review candidates, subject to actual local proof and review findings. |
| #3286 | New green candidate, two unresolved findings and no current submitted independent verdict | Finish the existing review and feedback before claiming it fixed. |
| #3314 | Published head still has exact-head FAIL and two unresolved threads | Verify and publish the reported local repair before transferring old results. |

[#3263][3263] · [#3274][3274] · [#3295][3295] · [#2975][2975] · [#3318][3318] · [#3332][3332] · [#3286][3286] · [#3314][3314]

Code review can proceed while a shared baseline fix is being verified. Final acceptance must still wait for the actual required proof. Apply the expensive-work limit to compiler, test and guest execution, not to all reviewer reading or an entire agent lifetime.

### Taskrock migration needs accurate records

The .5.2 parser consumes a submitted **PR review**, a literal `Reviewer:` line and a final nonblank `VERDICT: PASS head=<full 40-hex SHA>` or FAIL line. Several real historical reviews lack that header. Their findings remain useful, but the tool may not recognize them as gate evidence. Have the independent reviewer validate and submit the proper record for the actual candidate. Do not fabricate a PASS or relabel the author's work as independent review. [Parser][taskrock-parser]

Also, `pr merge` can return **queued**, not merged. Confirm GitHub's actual merge, then inspect retargeting results; the implementation supports revisiting an already merged parent to retarget remaining children. An exit code of zero can coexist with `retarget_failures` or `retarget_error`. Retargeting the base is still not proof of a correct child diff. [Queue and retarget implementation][taskrock-merge]

## 3. Coordinate one release decision and remove arbitrary waiting

The new .122 gate is progress, but release .122 is not exclusively reserved for Speed M1. **#3346 is already preparing .122 for #3345's artifact-download fix**. It initially targeted that feature branch and was retargeted to main after #3345 merged. It remains an open release-preparation PR, not a published tag. The release owner reports being blocked by #3334 too. [Release prep][3346] · [Artifact fix][3345] · [Coordination request][release-coordination]

The coordinator should join the release owners now, choose one verified source ancestry and coordinate the introducing-commit markers, version/lock updates, release qualification and actual distribution digests. Reuse the existing prep where appropriate. If another legitimate release takes the number, derive the next future gate from actual tags and manifests.

The Docker lane's package-scope problem is real: both enumeration and lane invocation can use `--workspace`. A runtime test filter does not prove that unrelated test binaries avoided compilation. Its producer needs selected-package compilation and preserved coverage evidence before #3248 can adopt it. [Lane finding][lane-finding] · [List helper][list-helper] · [Lane invocation][lane-invocation]

Combining qualified fixes in one release can be efficient. A roughly one-day wait or a mandatory .122-then-.123 calendar is a scheduling choice, not a correctness requirement. Decide at the next actual release opportunity from ready changes, their consumers and measured work remaining. Keep production on released helpers and preserve normal release qualification. Do not make unrelated work wait for an arbitrary version number or batch.

## 4. The routing work is real, but its acceptance needs repair

#3347 addresses a genuine disagreement between the renderer and admission inventory. The chosen route keeps eligible same-repository PR, push and merge-group jobs on the Mac, with forks, schedule/manual events, Docker and privileged jobs hosted. Source generation, inventory eligibility and displayed acceptance must agree. The task can fix the configured Mac case without automatically proving every generic case in #3028. [Routing task][3347] · [Renderer][renderer] · [Inventory construction][inventory-construction]

Two avoidable acceptance problems need correction before implementation is judged:

1. **The file allowlist contradicts the helper-pin change.** #2900's new comment proposes .123 but permits only five paths. `release.yml` embeds the helper version, source SHA and digests; #3248's existing pin regeneration changes six paths, including that workflow. Allow all deterministic reviewed generated outputs, or land a separate complete pin adoption first. Do not leave stale generated values or hand-edit around the generator. [Routing decision][routing] · [Embedded release pin][release-yml] · [Existing regeneration][3248-files]
2. **The issue bodies still contain conflicting routing predicates.** At 13:21, #2900's Done-when section had been amended to thirteen Mac and three hosted jobs. Its older Outcome/Decisions still sent schedule and manual events to the Mac and excluded `release.yml`; #2944 still contained a universal-label check. Finish aligning both issues with one explicit event/job/runner matrix and the hosted exceptions.

The authority inventory must bind the exact reviewed workflow bytes used by the actual canary. Matching a job count or runner label is insufficient. Refresh the trusted inventory after any workflow-content-changing rebase. Host refusal of mismatched workflow bytes does not prove how an acquired worker reports unsupported work. Test those behaviors separately. [Runtime workflow verification][workflow-verifier] · [Unsupported-condition task][2956]

#3348 records a real operational update need and explicitly blocks final #2944. It should not block the first safe canary if its own prerequisite contract permits that. A drained, verified change to one active policy may be sufficient; overlapping policy generations are a wider design. Determine the required behavior and record the decision rather than silently waiving the final blocker or expanding the first run into a general hot-rotation project. [Rotation task][3348]

## 5. The global heavy-work claim and timing diagnosis are not yet proven

The transcript shows the lock was introduced and agents were notified. It also reports 8–11 legacy test runs still active. It does not expose the lock implementation or acquisition history. The initial unmatched-glob error could belong to a later listing; it proves neither lock correctness nor lock failure. UI counts such as “62 background tasks” and agent elapsed hours are not counts of simultaneous builds or the runtime of a particular command.

Use a small operational proof: one real two-contender handoff with the common lock identity, atomic acquisition primitive, owner/task, requested/acquired/released times, actual child process group or VM reservation, and inherited heavy groups still draining. This proves serialization of the observed contenders; also verify that the remaining owned heavy workloads use the common admission path. Hold ownership through child completion and cleanup. Do not hold the expensive slot during network polling, unrelated planning or a wait for another worker that also needs it. Diagnose owned stalled work before taking over, preserving unrelated work and guests.

The transcript's 18-PR medians do not establish that review is the exclusive bottleneck. No per-PR rows, per-metric denominators or exact event pairings were published. Green-to-review elapsed time can contain fixes, restacks, local verification and inactivity. PASS-to-queue differs from time after the later of green and PASS. A separate check of the newest eighteen *landed* main PRs in the initial snapshot found 1.90 minutes from first PASS to final admission and 0.54 minutes from the later of the last green and PASS on the final head already present before admission. Different cohorts can legitimately yield different medians; none of these alone attributes the present stall.

Publish the already collected cohort rows, or withdraw the exclusive diagnosis. For immediate scheduling, one timeline for #3334 and one independent root is sufficient. The reported zero page-outs in a bounded sample is useful, but “not swapping” overstates a sample that also reported some swap-ins. No paging observation explains the two assertion failures without a causal join.

## 6. #3335 improved, but one small final correction remains

The new evidence commit applied the aggregate cutoff count, four medians, direct queue histories, more careful CPU/swap wording and a review/publication distinction. Its Required check passed at 13:16:32 UTC and both automated reviews completed. The placement thread is resolved, no queue admission was observed through the 13:21 timeline read, and the PR remains intentionally open. The specialized independent evidence attestation was still pending at 13:23. This is genuine evidence work, not a missing product merge or a completed final audit. [Exact correction][evidence-diff] · [Placement reply][placement] · [Current Required](https://github.com/tailrocks/velnor-new/actions/runs/46266423933/job/141357706258)

At `afbb28aa…`, residual corrections are bounded:

- #3302's row points to an earlier draft failure at 10:03:05 UTC. The latest completed pre-cutoff failure was at 10:12:32. The aggregate 48/11/1 remains correct.
- The positive reuse statement still needs the **planner** log: it accepted the queue commit at 09:46:05.5084527 UTC. The Rust job's later work does not negate that recognition.
- Branch category G still needs the existing historical-head and retention join, including #3208's exact head and the recorded holds. Preserve both staged indexes; a changed index count/digest is not an owner-confirmed transfer.
- Align the precision wording for timing formulas and obtain the pending independent report review on the final published revision. Automated code-review completion is not the same as reproducing the evidence.

[Correct #3302 job][3302-job] · [Positive planner log][reuse-log] · [Revised branches][branches] · [Historical PR][3208] · [Retention decision][retention]

Keep these corrections separate from the implementation critical path. Do not restart the inventory or hold the shared regression fix for them.

## Recommended next update from the implementation agent

The next meaningful checkpoint should identify the #3334 fix candidate and its result, a single release owner/plan shared with #3346, a demonstrated heavy-slot handoff, and the outcome of an independent review on an unaffected candidate. Each should name the exact next action if still blocked. Continue into actual merges and the existing runner/reuse acceptance; do not stop after collecting those checkpoints.

There is no demonstrated need for a new manual action by the user. Send the accompanying focused follow-up to the active goal coordinator. It preserves the original autonomous scope, the verification gates and the final Mac/Docker/reuse proof, while correcting the next execution order.

[main]: https://github.com/tailrocks/velnor-new/commit/bd9e82703e7311dca03365525cde0bc4622d9ed8
[merged]: https://github.com/tailrocks/velnor-new/pulls?q=is%3Apr+is%3Amerged+base%3Amain+merged%3A2026-11-29
[milestone]: https://github.com/tailrocks/velnor-new/milestone/10
[release]: https://github.com/tailrocks/velnor-new/releases/tag/tools-v0.1.121
[pin]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.velnor/rust-ci.lock
[3313-source]: https://github.com/tailrocks/velnor-new/blob/a0bca0f83f28bd8e97dd95967ca8a0482771ecbd/crates/velnor-model/src/test_lane.rs#L48-L50
[3286-run]: https://github.com/tailrocks/velnor-new/actions/runs/46263356673/job/141347859797
[evidence-diff]: https://github.com/tailrocks/velnor-new/compare/56e5251146e01e46e98cf385da54bf1b6a4e0fd9...afbb28aabcd4efef06060bbaa4e8c6731dcf8073
[placement]: https://github.com/tailrocks/velnor-new/pull/3335#discussion_r4731533116
[routing]: https://github.com/tailrocks/velnor-new/issues/2900#issuecomment-7256334637
[taskrock-parser]: https://github.com/tailrocks/taskrock/blob/v0.5.2/crates/taskrock/src/pr/snapshot/rest.rs#L345
[taskrock-merge]: https://github.com/tailrocks/taskrock/blob/v0.5.2/crates/taskrock/src/pr/merge.rs#L158
[old-failure]: https://github.com/tailrocks/velnor-new/actions/runs/46258178563/job/141331616319
[3313-failure]: https://github.com/tailrocks/velnor-new/actions/runs/46263452997/job/141348142548
[3033-failure]: https://github.com/tailrocks/velnor-new/actions/runs/46261568066/job/141342425437
[main-rust]: https://github.com/tailrocks/velnor-new/actions/runs/46259948882/job/141337227437
[3334]: https://github.com/tailrocks/velnor-new/issues/3334
[3334-plan]: https://github.com/tailrocks/velnor-new/issues/3334#issuecomment-7255489528
[3334-branch]: https://api.github.com/repos/tailrocks/velnor-new/git/ref/heads/feat/issue-3334
[release-coordination]: https://github.com/tailrocks/velnor-new/issues/3334#issuecomment-7256399868
[3263]: https://github.com/tailrocks/velnor-new/pull/3263
[3274]: https://github.com/tailrocks/velnor-new/pull/3274
[3295]: https://github.com/tailrocks/velnor-new/pull/3295
[2975]: https://github.com/tailrocks/velnor-new/pull/2975
[3318]: https://github.com/tailrocks/velnor-new/pull/3318
[3332]: https://github.com/tailrocks/velnor-new/pull/3332
[3286]: https://github.com/tailrocks/velnor-new/pull/3286
[3314]: https://github.com/tailrocks/velnor-new/pull/3314
[3346]: https://github.com/tailrocks/velnor-new/pull/3346
[3345]: https://github.com/tailrocks/velnor-new/pull/3345
[lane-finding]: https://github.com/tailrocks/velnor-new/pull/3248#discussion_r4729937804
[list-helper]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-ci/src/nextest_list.rs#L79-L92
[lane-invocation]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-render/src/cargo_features.rs#L15-L28
[3347]: https://github.com/tailrocks/velnor-new/issues/3347
[renderer]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-render/src/workflow.rs#L245-L273
[inventory-construction]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-gen/src/job_authority/jobs.rs#L28-L52
[release-yml]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.github/workflows/release.yml#L48-L53
[3248-files]: https://github.com/tailrocks/velnor-new/pull/3248/files
[workflow-verifier]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-runner-host/src/launch/execution_authorization/source/verifier/workflow_verification.rs#L99-L119
[2956]: https://github.com/tailrocks/velnor-new/issues/2956
[3348]: https://github.com/tailrocks/velnor-new/issues/3348
[3302-job]: https://github.com/tailrocks/velnor-new/actions/runs/46250478060/job/141309440725
[reuse-log]: https://github.com/tailrocks/velnor-new/actions/runs/46248992328/job/141302616052
[branches]: https://github.com/tailrocks/velnor-new/blob/afbb28aabcd4efef06060bbaa4e8c6731dcf8073/docs/reviews/speed-m1-evidence-20261129T093622Z/05-branches.md
[3208]: https://github.com/tailrocks/velnor-new/pull/3208
[retention]: https://github.com/tailrocks/velnor-new/issues/574#issuecomment-7199669661
