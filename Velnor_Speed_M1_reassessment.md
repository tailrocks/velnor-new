# Velnor Speed M1: reassessment after evidence PR #3335

## Decision

**Keep delivering, reduce competing verification work on the Mac, and finish the release, runner and reuse integrations already underway.** The evidence does not support “nothing is merging,” a blanket pause for a broken main branch, or treating every retained branch as undelivered work. It does show a large unfinished queue, highly contended local verification, repeated substantive review findings, and a gap between merged components and demonstrated product behavior.

The evidence PR is useful enough to act on now. It still contains material numerical and classification errors after its reported independent PASS. Correct those in one focused update while implementation continues. A second broad evidence-collection exercise would delay the work without resolving the concrete blockers identified below.

This reassessment is read-only. No repository, PR, issue, branch, runner or Mac configuration was changed. Research and independent cross-review used GPT-6.2 Astra and GPT-6.2 Sol at ultra effort. The separate implementation prompt contains no model or effort instructions.

## Evidence and clocks

The primary packet is [PR #3335][packet-pr], pinned to **`56e5251146e01e46e98cf385da54bf1b6a4e0fd9`**, containing ten Markdown files. Its collection interval was November 29, 2026, 09:36–about 10:40 UTC, or **16:36–about 17:40 ICT**. Its open-PR cutoff is 10:20 UTC, or 17:20 ICT. The later 11:32 drift section is a separate observation.

This reassessment read live GitHub state around **12:10–12:22 UTC / 19:10–19:22 ICT**. The later source analysis pins main to **`bd9e82703e7311dca03365525cde0bc4622d9ed8`**. Mac measurements come from the collector's earlier observations; this session did not access the Mac. The timings below were independently reconstructed from per-PR metadata, check histories, posted review verdicts and GitHub queue events. Separate observations must not be combined into a fictional single snapshot. [Collection scope][method] · [Independent review in the packet][packet-review]

**Closing refresh, 12:27 UTC / 19:27 ICT:** main and the latest release (.121) were unchanged. Open PRs increased from 49 to **50** after [#3336](https://github.com/tailrocks/velnor-new/pull/3336) was created. The milestone remained **108 open, 80 completed and 15 not planned**, with 203 unique issues returned. Five heads changed since the frozen 49-PR list, including #3033, #3280 and #3311. The comparisons and candidate table below retain their original cutoffs and require a fresh gate before action. #3033's new candidate subsequently completed with a failed Required check, covered below.

## 1. Delivery is continuing; product acceptance is still incomplete

| Measure | Evidence packet | Later observation | Meaning |
|---|---:|---:|---|
| Repository open PRs | 60 at 10:20 UTC | 49 around 12:10 UTC | The backlog is shrinking while new work arrives. |
| Milestone 10 open issues | 122 | 108 at 12:12 UTC | Tracker progress continued. |
| Milestone completed issues | 66 | 80 at 12:12 UTC | These are completion states, not independently proven product acceptance. |
| Milestone not-planned issues | 15 | 15 at 12:12 UTC | Exclude these from delivered-feature counts. |
| Main-target landings in the packet's timing cohort | 76 | Historical cohort retained for comparable statistics | Do not mix subsequent landings into its medians. |

The later milestone query returned all 203 unique issues. Of the 60 reported PRs, 43 remained in the later 49-PR list, 17 had departed and six had arrived. Eighteen of the 43 retained PRs had changed heads. Main also contained 18 commits after the report's closing main SHA. These observations establish continued delivery and explain why assigning repairs from the old table alone would create duplicate or obsolete work. They do not establish how much of the finished system has been accepted. [Milestone inventory][milestone-packet] · [Milestone][milestone] · [PR snapshot][pr-packet] · [Main comparison][main-compare]

The packet explicitly leaves acceptance unknown for every issue. Therefore “95 closed” cannot become “47% of the product complete”: 15 were not planned, tasks have different sizes, and the final live runner and reuse endpoints remain unproven.

### Where the elapsed time sits

For the **76 landed main-target PRs**, independently reconstructed timestamps give:

| Metric | Result | Limit |
|---|---:|---|
| Median creation to merge | 178.5 minutes using the packet's rounded per-PR rows | Includes only landed PRs. |
| Median creation to merge, initiative-linked cohort | 273 minutes | 46 PRs; linkage uses milestone closing issues. |
| Median creation to merge, other cohort | 93.5 minutes | 30 PRs; indirect initiative work may be included. |
| Median creation to final queue admission | 170.13 minutes | Does not separate coding, testing, dependency, review or idle time. |
| Median final queue admission to merge | 10.61 minutes | Excludes elapsed time before a removal and readmission. |
| Median later public proof signal to final admission | 15 seconds | 75 PRs with both posted head-specific PASS and green Required. |
| Admission within five minutes of the later signal | 70 of 75 | Public signals are proxies; private local readiness was not observed. |

**The observed landed cohort does not show widespread neglect after both public proof signals exist.** Most of its elapsed time precedes final queue admission. That is where the next investigation should join existing task ownership, local gate and review timestamps for a small set of consequential PRs. The still-open cohort may behave differently; survivor selection prevents extending the result to every open PR. Separately calculated medians must not be added or subtracted to allocate time among phases. [Published landing cohort][timing-packet] · [Example actual queue events][queue-example]

Repeated queue attempts also matter. #3317 took 26m46s from first admission to merge, but only 8m44s after its final admission. #2958 took about 159 minutes from first admission, versus about 11 minutes after its final admission. A run-start proxy hides that history. [#3317 timeline][queue-example] · [#2958 timeline][queue-long]

## 2. The Mac evidence justifies changing the concurrency policy

The collector sampled an **18-core, 128-GiB Mac** three times. One-minute load was **392.69–402.96**, with **241–311 runnable processes** and **14–16 `cargo-nextest` processes** present. It also recorded 18–45 Cargo processes and approximately 37,971–38,019 MiB used out of 38,912 MiB allocated swap. The two scheduler windows showed mean admission waits of 58.7 and 24.3 seconds. [Mac observations][mac-packet]

This supports treating local contention as an urgent throughput problem. It does **not** prove that every test timeout was caused by contention, that every Nextest process had a full test pool running, or that the host was actively paging at a particular rate. The report lacks the contemporaneous job/phase/resource joins needed for those causal claims. Scheduler waits overlap and are not per-build latency.

The existing “at least ten agents,” “start every ready task,” and immediate stacking rules can create more expensive work than this one machine can service. Parallel research and review are useful; independent full test pools competing on the same Mac can delay the critical path. Per-run Nextest limits alone do not create a shared machine budget. [Current Nextest configuration][nextest]

**Recommended operating change:** initially admit one expensive verification stream on the Mac, with an explicit shared budget covering compilation, Nextest and guest jobs. Keep lightweight review, implementation and evidence reconciliation parallel. Let existing owned work drain or cancel only clearly superseded owned work. Measure actual throughput before raising the limit. One stream is a conservative recovery setting, not a measured universal optimum.

Preserve dirty worktrees and both recorded staged indexes. Establish ownership of the existing running OrbStack guest before using it. No bulk process killing, VM recreation or branch pruning follows from these measurements. [Worktrees][worktrees] · [Guest observations][mac-packet]

## 3. The reported main-CI emergency needs a precise correction

At the later read, main `bd9e8270…` had a **successful CI run**, including Required and Cache. The preceding main push was also green. The earlier red Cache jobs for #3283 and #3297 did not prevent those two PRs from merging. Their queue-removal events occurred at the merge or within one second. That is not evidence of ejection for failed verification. [Current main run][main-run] · [#3283 queue run][queue-3283] · [#3297 queue run][queue-3297]

The active branch rules identify **Required** as the required status context. The project explicitly defines **Cache as advisory**. A red aggregate workflow therefore cannot, by itself, establish a failed merge gate. A different sampled queue run, for #3333, really did fail Required because of two Nextest-configuration assertions; a subsequent passing HEADGREEN candidate contained that work before it merged. These are different incidents. [Branch rules][rules] · [Cache policy][goals] · [#3333 failed group][queue-3333]

The attestation warning remains worth fixing. The red job reported `velnor-runner-attestation` compiling despite usable restored inputs. The later green pushes ran a narrower workload: one standalone crate check rather than the earlier twenty. They do not prove that the affected unit or classifier was repaired. The released .119 and .121 classifier source also matched. Investigate the restored unit, requested compilation configuration and actual compiler work on a comparable affected run. Keep the performance contract visible while allowing unrelated, eligible changes through the normal merge gate. [Red Cache job][cache-red] · [Later push Rust job][main-rust]

## 4. The current delivery blockers are specific

### Release and Docker-lane adoption

At the later read, **tools-v0.1.121 was released**, main still adopted **0.1.119**, and #3313's head `68247ed0…` had green Required but an explicit review FAIL: its proposed .121 feature gate named a version already published without that change. The next release had not appeared. [#3313 verdict][3313-review] · [Published release][release] · [Adopted lock][lock]

This has an ordered solution, not an unavoidable bootstrap deadlock:

1. Refresh real tags and manifests. Land the producer change using the next genuinely future gate and corresponding source tests/sample fixtures. Keep operational consumers on released inputs.
2. Do not prematurely raise the producer manifest to the same future version: the gate checker includes the head manifest in its current-version floor.
3. Prepare the release after the producer lands, recording the actual introducing commit, required version/lock changes and normal qualification. Publish an immutable release from the verified default branch.
4. Adopt that actual release in #3248, regenerate canonical outputs and prove the hosted Docker lane.

The checker simulation confirmed this ordering, but it is not a substitute for the branch's own gate. #3248 also has an independent scope finding: unrestricted Nextest default/universe listings can compile unrelated packages while selecting Docker tests from one package. Fix the selection behavior and prove both coverage and exclusion. Its duplicate-unit Cache signature differs from the main attestation warning. [Gate checker][helper-gates] · [Release precedent #3241][3241] · [#3248 scope finding][3248-thread]

### Sandbox, native actions and Mac enrollment

Two source barriers remain on pinned main: `RustRunnerLauncher` defaults to closed, and production `run --jit` uses an empty adapter registry while local `exec` installs native adapters. A generated checkout/setup job therefore lacks an accepted production path even if a binary exists. [Launcher][launcher] · [JIT CLI][jit]

The older #3033 review found a real reservation-ownership flaw in retried network cleanup. Its earlier seven repairs had been accepted and a throwaway lane reportedly passed 66 tests, but the remaining isolation issue still blocked approval. **During this reassessment #3033 advanced to `aea50044…`**, a candidate repair with new cleanup regressions. The old FAIL belongs to `cbb0c7b7`; the new head had CI in progress and no posted head-specific verdict at the review cutoff. Review the new candidate before assigning the old fix again. [Old verdict][3033-review] · [New candidate][3033-head] · [Candidate CI][3033-run]

**Closing result:** that new candidate's Required failed at **12:27:40 UTC / 19:27:40 ICT**, while Cache passed. Its Rust job tested synthetic merge `2cb4bbd3…`, combining `aea50044…` with main `bd9e8270…`. Nextest reported 8,464 passed, two failed and three skipped. Both failures are `nextest_repo_config` assertions: the unscoped two-second default inventory and the macOS ARM64 integration tier's platform/deadline. The same assertion names failed in #3333's earlier queue run. Compare the same command on the pinned base and candidate before assigning a cause; neither a Mac-contention theory nor #3336's separate Clippy change explains these assertions yet. This is a real current merge blocker, in addition to missing current-head review. [Exact failing job](https://github.com/tailrocks/velnor-new/actions/runs/46261568066/job/141342425437)

#3286's native-action test was accepted, but its current reviewed head still required rebasing `cli.rs` while preserving main's JIT input handling and tool-cache setup. Its fixture writer and job-derived facts do not establish the production authorization boundary. Integrate host-verified facts, scoped read-only stores and the privileged broker, then prove a GitHub-acquired job through the actual sandbox. Completing #3033 covers one sandbox unit; it does not discharge every tool-store and transport requirement. [#3286 review][3286-review] · [Broker decision][broker] · [Sandbox units][sandbox]

The collector found no expected host service, binary or heartbeat in its bounded Mac searches, and no correlated Mac job within its sampled GitHub jobs. That is strong evidence that the requested deployment was not demonstrated there. It is not proof that no custom runner has ever operated elsewhere. The 492 jobs come from latest attempts of `repository-checks.yml`; separately, only two of 387 generated-CI runs had job lists read. A Linux ELF, runner registration or heartbeat alone is not live acceptance. [Mac scope][mac-packet]

### PRs that should be finished rather than displaced by new work

These are assignments to refresh and verify, not unconditional merge approvals:

| PRs | Observed obstacle | Next action |
|---|---|---|
| #3263, #3295, #3274 | PASS/green evidence exists, but live metadata reported conflicts against main | Recover each intended delta after parent squash, verify the new candidate and merge normally. |
| #3274 → #3282 | Child remains stacked | Land the repaired parent, then refresh the child. |
| #3311 | Clean against open #3280, not independent main readiness | Resolve #3251 → #3280 base chain or prove a genuinely independent delta. |
| #3253 → #3264, #3304 | Current review work and unresolved feedback | Resolve the specific correctness findings and obtain current-head verdicts. |
| #3318, #3332 | Green Required, no posted authored verdict in the read | Assign independent review. |
| #3322, #3330 | Green Required with specific unresolved test/behavior findings | Prove observable outcomes and complete review. |
| #3314 | Green Required, exact-head FAIL and unresolved threads | Finish handover/controller behavior proof. |

GitHub's auto-retargeting after a parent merge is not equivalent to a successful restack. Nor should a clean retarget automatically trigger a rewrite: inspect the intended delta and current candidate first. Public check status alone cannot establish missing local proof, current task ownership or permission to ignore feedback. [PR list][pulls] · [#3263][3263] · [#3311][3311] · [#3314][3314]

## 5. The generator has useful machinery, but adoption and acceptance lag

The architecture has relevant mechanisms: project selection, cache evidence, released helpers, pinned generated workflows and reuse predicates. The new evidence does not establish that it already gives the fastest trustworthy delivery, and it gives no reason to replace the architecture wholesale.

**Queue-to-push recognition works in a directly inspected pair.** The push planner explicitly recognized a passed merge-group run on exact commit `d32228b3…`. The report's statement that no log shows reuse is incorrect. However, its Rust job still took **200 seconds**, including about **47 seconds restoring inputs** and **99 seconds across twenty standalone checks**. Format, lint, docs and tests skipped; those default-feature checks had not run in the queue job. A blanket skip would remove distinct coverage, and #3305 records a real coverage gap. [Planner log][reuse-plan] · [Queue Rust job][reuse-queue] · [Push Rust job][reuse-push] · [Coverage issue][coverage]

Two remaining tracks must be distinguished:

- **C04a:** PR-to-queue machinery merged in #3092, but reuse is off by default and the pinned project configuration does not opt in. Enable and prove it under its trust and candidate-coverage predicates. Merged capability is not activated capability.
- **C04b:** finish trusted generation publication/promotion and covered-push reuse through #2909 and its dependencies. Preserve all selected and default-feature coverage, generation completeness, authority and cold fallbacks. Prove an eligible push executes **zero root Rust steps, including restore**. Promotion must use the privileged publishing path, not direct job writes.

[C04a configuration][reuse-config] · [Project configuration][ci-config] · [C04b decision][c04b]

The pinned workflow remains 98,414 bytes with 15 generated job definitions; the reviewer recomputed its digest and matched the authority inventory. These are structural facts, not proof that every job or log is readable. Keep stable machine identifiers and required receipts, while presenting normal users with clear phases, selection/skip reasons, cache outcomes and failures. Move bulky diagnostic payloads behind explicit debugging or bounded machine-readable outputs. Review representative normal and failure runs as well as the YAML. [Generated workflow][workflow] · [Authority inventory][inventory] · [Workflow design rules][goals]

There is concrete evidence for the readability concern. An earlier independently audited normal push log on November 29 contained **4,940 lines and about 2.0 MB**, with **85.1% of the bytes in compiler-artifact JSON lines** and no runner debug markers. This is one raw downloadable log, not a measurement of the collapsed UI or every run. It nevertheless demonstrates diagnostic volume in an ordinary run. Keep the structured stream for compilation/cache evidence while rendering concise progress and actionable diagnostics to the console. Use clear job names such as “Plan checks” and “Rust checks,” preserve stable IDs and receipt matching, and verify success, failure and cancellation views. Do not replace the graph with a single opaque step. [Audited normal log](https://github.com/tailrocks/velnor-new/actions/runs/46238223176/job/141269034116)

The performance scorecard should use the existing contracts: no selected crate means no Rust job; warm unchanged work means zero downloads/compiles; only selected work compiles; start-to-first-Cargo including restore is at most 30 seconds; jobs do not grow with crate count; cache stays within the stated budget; ordinary Required latency and runner-minutes do not regress. Hosted timing targets use medians of at least three ordinary runs. [Targets][goals]

A local runner can reduce queue, setup and data-transfer costs. Writing it in Rust does not itself demonstrate an advantage. Compare official and custom engines on the same controlled Linux ARM64 environment with equivalent inputs, coverage and independently controlled cold/warm states. Separately compare the existing fleet with the Mac service; that second result includes hardware, cache and queue differences. Neither comparison should run under uncontrolled competing heavy gates.

## 6. Corrections still required in #3335

| Finding | Required correction |
|---|---|
| Required counts mix times | Holding the report's 60 printed heads fixed, latest completed results through 10:20 UTC were **48 success, 11 failure, one with none**, not 50/10. #3272 and #3302 became green later; #3324 first completed seven seconds after cutoff. The printed heads themselves remain conditional because ordinary pushes during the collection interval were not excluded. |
| Four incorrect segment medians | Creation-to-first-Required medians are **134.87 / 193.83 / 48.07 minutes** for all / initiative / other cohorts. Initiative creation-to-first-PASS is **266.19 minutes**. These use raw elapsed seconds and the ordinary middle-pair median. Creation-to-merge medians already reproduce. |
| Queue entry called unavailable | REST timelines expose actual queue-add/remove events. Use first and final admission separately and retain retries. |
| Branch category overstates unknown work | Of 123 category-G refs, 119 match prior names and full SHAs. Of those, 49 have historical merged-main PR ancestry, 45 have recorded replacement/rejection and 73 carry retention holds. Across all classes, 152 prior held names/tips still match. Preserve semantic-residue and hold decisions separately. |
| Worktree history conflated with remote tips | WT-13/16/68 match final PR heads of #3315/#3317/#3259. Absence from current remote tips is not “never published.” Qualify the staged-diff prose to distinguish the 14-file index from a separate 20-file index. |
| Reuse log overlooked | The inspected push planner explicitly logged exact-commit merge-group recognition. Zero-root-step acceptance remains incomplete. |
| CPU claim too strong | A decayed process CPU average is not a lower bound on instantaneous use. Swap occupancy does not establish current paging rate. [Apple's process-accounting definition](https://github.com/apple-oss-distributions/adv_cmds/blob/main/ps/ps.1#L255-L260). |
| Review-to-publication bridge incomplete | The reviewed `097f0d7…` object was unavailable through the checked remote endpoints. The final parent/files are verified, but the author-reported “only nits, attestation and rebase” delta needs local blob comparison or a fresh focused review of the published revision. This does not imply the local review never occurred. |
| Local ownership and readiness unjoined | Existing task claims, gate timestamps and per-PR local proof were not joined to the current blockers. Read these narrowly for the next delivery wave; do not assume unavailable evidence means inactivity. |

[PR/check table][pr-packet] · [Timing table][timing-packet] · [Branch report][branches] · [Worktree report][worktrees] · [Review attestation][packet-review]

The branch correction is operationally important. Two “no PR” refs are the exact head of closed #3208; other retained refs are ancestors of merged PRs or fixtures. Historical ancestry does not prove every hunk remains useful today, but it disproves a simple count of 123 independent abandoned implementations. Preserve explicit holds and examine only genuine residual work. [#3208 preservation decision][branch-hold] · [Roadmap retention decision][retention]

#3335 itself now has a successful ready-for-review Required run, with Rust skipped. Its unresolved placement feedback concerns dated evidence under the evergreen-docs rule. The owner requested a dated, committed Markdown evidence PR; the collector chose `docs/reviews/`. Do not claim the owner originally named that directory or waived the documentation policy generally. Resolve the feedback against the actual request and repository rule. The accompanying corrective prompt explicitly retains this one dated handoff in its existing location. Correct the evidence and review the final revision. **Leave this evidence PR open for the requested handoff; it is not a missing product merge.** [Report check][report-check] · [Placement thread][placement]

## 7. What completion should visibly demonstrate

The next agent update should lead with merged changes and accepted behavior, then explain the few remaining blockers. It should show:

1. A bounded local verification budget and measured critical-path gates, without losing coverage.
2. The producer fix landed, an immutable qualified release published, and the Docker consumer actually adopted and verified.
3. Sandbox/native-action/store authority integrated, the Mac host enrolled using existing authorization, and a real acquired job correlated to the installed worker's build and digest.
4. The required five successful `pull_request` runs of `ci.yml` and one covered push run ID, checked against the current event/job matrix. Actual eligible, non-skipped jobs must identify `velnor-mac` and the deployed worker. Hosted exceptions remain explicit.
5. A successful hosted `rust-lane-local-mode` on `ubuntu-latest`, the prescribed hosted Docker PASS set (at least 57), zero matching Docker tests in the Mac root, the separate one-pass container/services rejection preflight, and no guest Docker binary/socket or unexpected OrbStack container/volume activity.
6. Active PR-to-queue reuse, complete trusted covered-push reuse with zero executed root Rust steps, and preserved default-feature verification.
7. Measured generator and runner outcomes with readable normal workflows, honest skips, no inferred performance percentages and no closure based merely on a merged component.

[Initiative acceptance][initiative] · [Host enrollment][host] · [Docker acceptance][docker-acceptance] · [Live acceptance task][qualification] · [Routing amendment][routing]

**No further broad Mac collection prompt is needed before acting.** The remaining collection belongs inside implementation: current candidate ownership/proof, bounded resource measurements, release/adoption evidence and the actual live acceptance runs. Preserve the original autonomous goal, while replacing the fixed concurrency quota and speculative stacking pressure with completion-driven scheduling.

All source references are linked beside the relevant findings. Reconstructed timings use timestamp differences per PR before aggregation, ordinary medians, and first/final queue admissions as separate events. A public PASS means a posted verdict for the stated head; it is not independent verification of every unpublished local command.

[packet-pr]: https://github.com/tailrocks/velnor-new/pull/3335
[method]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/01-snapshot-and-method.md
[packet-review]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/09-independent-review.md
[milestone-packet]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/02-milestone-10.md
[milestone]: https://github.com/tailrocks/velnor-new/milestone/10
[pr-packet]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/03-open-pull-requests.md
[main-compare]: https://github.com/tailrocks/velnor-new/compare/1e6db46c7d6863e39cff3b3bec1f320359b28d4f...bd9e82703e7311dca03365525cde0bc4622d9ed8
[timing-packet]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/04-landings-and-timing.md
[queue-example]: https://api.github.com/repos/tailrocks/velnor-new/issues/3317/timeline
[queue-long]: https://api.github.com/repos/tailrocks/velnor-new/issues/2958/timeline
[mac-packet]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/08-mac-host-and-runner.md
[nextest]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.config/nextest.toml
[worktrees]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/06-worktrees-and-staged-patches.md
[main-run]: https://github.com/tailrocks/velnor-new/actions/runs/46259948882
[queue-3283]: https://github.com/tailrocks/velnor-new/actions/runs/46259493852
[queue-3297]: https://github.com/tailrocks/velnor-new/actions/runs/46259564460
[rules]: https://api.github.com/repos/tailrocks/velnor-new/rules/branches/main
[goals]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/docs/goals.md
[queue-3333]: https://github.com/tailrocks/velnor-new/actions/runs/46258178563
[cache-red]: https://github.com/tailrocks/velnor-new/actions/runs/46258717522/job/141334375150
[main-rust]: https://github.com/tailrocks/velnor-new/actions/runs/46259948882/job/141337227437
[3313-review]: https://github.com/tailrocks/velnor-new/pull/3313#pullrequestreview-6102732361
[release]: https://github.com/tailrocks/velnor-new/releases/tag/tools-v0.1.121
[lock]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.velnor/rust-ci.lock
[helper-gates]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/scripts/check-helper-gates.sh
[3241]: https://github.com/tailrocks/velnor-new/pull/3241
[3248-thread]: https://github.com/tailrocks/velnor-new/pull/3248#discussion_r4729937804
[launcher]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-runner-host/src/rust_runner/mod.rs#L89-L107
[jit]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/crates/velnor-runner/src/cli.rs#L203-L295
[3033-review]: https://github.com/tailrocks/velnor-new/pull/3033#pullrequestreview-6102400356
[3033-head]: https://github.com/tailrocks/velnor-new/commit/aea50044b3afe0df4b8f77f560f87c7102c49db0
[3033-run]: https://github.com/tailrocks/velnor-new/actions/runs/46261568066
[3286-review]: https://github.com/tailrocks/velnor-new/pull/3286#pullrequestreview-6102608210
[broker]: https://github.com/tailrocks/velnor-new/issues/2931#issuecomment-7226494283
[sandbox]: https://github.com/tailrocks/velnor-new/issues/2911#issuecomment-7223315873
[pulls]: https://github.com/tailrocks/velnor-new/pulls
[3263]: https://github.com/tailrocks/velnor-new/pull/3263
[3311]: https://github.com/tailrocks/velnor-new/pull/3311
[3314]: https://github.com/tailrocks/velnor-new/pull/3314
[reuse-plan]: https://github.com/tailrocks/velnor-new/actions/runs/46248992328/job/141302616052
[reuse-queue]: https://github.com/tailrocks/velnor-new/actions/runs/46248318679/job/141300542681
[reuse-push]: https://github.com/tailrocks/velnor-new/actions/runs/46248992328/job/141302714037
[coverage]: https://github.com/tailrocks/velnor-new/issues/3305
[reuse-config]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/generator/CONFIG.md#L114-L136
[ci-config]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.velnor/rust-ci.toml
[c04b]: https://github.com/tailrocks/velnor-new/issues/2909#issuecomment-7231400480
[workflow]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.github/workflows/ci.yml
[inventory]: https://github.com/tailrocks/velnor-new/blob/bd9e82703e7311dca03365525cde0bc4622d9ed8/.velnor/job-authority-inventory.json
[branches]: https://github.com/tailrocks/velnor-new/blob/56e5251146e01e46e98cf385da54bf1b6a4e0fd9/docs/reviews/speed-m1-evidence-20261129T093622Z/05-branches.md
[branch-hold]: https://github.com/tailrocks/velnor-new/issues/3207#issuecomment-7249779576
[retention]: https://github.com/tailrocks/velnor-new/issues/574#issuecomment-7199669661
[report-check]: https://github.com/tailrocks/velnor-new/actions/runs/46260061694/job/141337775427
[placement]: https://github.com/tailrocks/velnor-new/pull/3335#discussion_r4731297601
[initiative]: https://github.com/tailrocks/velnor-new/issues/2876
[host]: https://github.com/tailrocks/velnor-new/issues/2884
[docker-acceptance]: https://github.com/tailrocks/velnor-new/issues/2911#issuecomment-7241432259
[qualification]: https://github.com/tailrocks/velnor-new/issues/2944
[routing]: https://github.com/tailrocks/velnor-new/issues/2900#issuecomment-7249137025
