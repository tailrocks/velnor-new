Builder queue (ready, not started). Start one cluster as each agent frees a slot (20 max).
Q1 protocol (systems, high): 3078 renew, 3140 request_refresh, 3080 SourceFault
Q2 logs + mock_github (systems): 3079 (overlaps 3078 on mock_github.rs, so start after Q1's 3078 PR opens, stacked on it)
Q3 git/delta (systems): 3083 is_ancestor, 3087 delta_freshness
Q4 macOS trust (systems): 3141 orb trust, 3212 TLS roots
Q5 CI (cicd): 3220 rustup targets, 3221 mv shim, 3222 os key (3220/3222 regenerate ci.yml: after the 3058 cluster)
Q6 misc (systems): 3219 DDL pin test
Held: 3073 (overlaps 2911), 3234 (blocked by 2911), 3057 (waits for 3033)
Started: Q1 (3078 3079 3140 3080), Q3 (3083 3087), Q4 (3141 3212)
Q7 velnor-rust audit seals (systems): 3014, 3024, 3025, 3029
Q8 runner protocol wire (systems, high): 3017 variables, 3018 acquire retry, 3019 http stream, 3030 token mapping
Q9 CI (cicd): 3016 nextest timeouts, 3023 HOME_PATHS, 3028 cleanup_runner (gen)
Q10 exec/adapters (systems): 3031 skip early, 3035 case-insensitive handles, 3041 with: tests
Q11 broker fs/locks (systems): 3034 dirty root, 3036 lock repair, 3038 prune refs
Q12 artifact + admission (systems, high; shares github-actions-reference.md, so stack): 3037 http refuse, 3039 header wait, 3040 deviation (NO code comment: the deviation goes only in the reference doc), 3044 shutdown reason
Q13 CI planner (cicd): 3032 tools_tree, 3042 cat-file batch (shares io/git.rs with 3014: put it after Q7 or in Q7), 3043 closure kinds
TODO after 03:48: file a Bug (taskrock friction): taskrock claim and ready use GraphQL only, and 20 parallel agents spend the 5000/h budget in minutes, which blocks claims. Wanted: a REST fallback or batching. Then claim every cluster issue not yet claimed (3001-3013 done).
From aa: Q5 gets #2924 (setup-velnor mv race; pair it with 3221's shim)
Q14 (cicd): 2928 renovate minimumReleaseAge, 2935 reuse lint task
Q15 (systems): 2933 run_verdict, 2939 cargo stderr, 2948 Required always runs (ci.yml regen: after the 3058 cluster and #3143 stage 2)
Q16 docs (docs-writer, haiku): 2921 host-credential runbook
From ac:
Q17 (systems): 2982 mirror loose copy (overlaps the broker clusters: after the git-fetch cluster), 2996 Secret body, 2998 remove_temp, 2999 private mode, 3000 glob error
Q18 (systems, high): 2997 eval memory limits (port from actions/runner)
Q19 (cicd): 2991 mise run gate, 2993 CARGO env, 2995 nextest timeouts (pair with 3016)
Q20 (systems): 2983 sibling features
From ab:
Q21 (systems): 2954 mbx private store, 2969 forced reads, 2979 one include scanner (velnor-rust/velnor-ci)
Q22 (systems): 2956 preflight condition parse, 2972 decode_acquired (high, protocol)
Q23 (cicd): 2950 AGENTS.md regen recipe, 2977 optional guard, 2964 known_command versions
Q24 (systems): 2981 orb output sentinel (pair with Q4 3141)
LAST: 2962 whole-tree no-comments gate. It edits about 1329 lines across crates/, so it starts only after the other clusters merge.
REVIEW QUEUE (these go before builders): PR 3254 (#3047, protocol: tailrocks-code-reviewer sonnet high)
Q25 (systems, medium): 3005 with the new decision (shared object re-hash verifier; replaces repair.rs verify too) - after the 3009/3011 stack merges
REVIEW QUEUE: PRs 3259+3272 (#3009, #3011 stacked)
3033 cross-model (opus high): PASS with lows.
  F1: the started pipe's write fd N leaks into every step. Fix: close N or set CLOEXEC right after the reopen, restore the strict fd check in stores.rs, and add a live row asserting a step has no N.
  Also: cleanup of the inherited fds before step spawn (close_range in exec/step.rs pre_exec?), so a future inheritable fd can't leak.
  F2: rename or count in output.rs:28.
  Nit: close_process_files only sets non-dumpable, so rename it.
  Waiting on the Sonnet security verify, then one fix round.
Q26 (systems, medium): 3001 with the new decision (TaskTracker, explicit kill, a 10 s drain in exec). Independent of the 3004 stack, so branch from main.
3004's stale refs: #3038 (delete refs the job does not name before the fetch) covers them. Q11 builds 3038, so stack it on 3004 when it starts.
BUG TO FILE: 'Check velnor-runner alone' (the no-feature build) runs only on push, schedule or dispatch, so a PR that breaks the no-feature build of velnor-runner passes PR CI and breaks main (found on PR 3273, seam.rs cfg). Wanted: run the no-feature cargo check on PRs whose paths touch velnor-runner.
BUG TO FILE: git stash is shared across worktrees. A builder's stash pop applied another builder's stash (feat/issue-3061). Encode it: the brief now forbids stash. Consider a hook or a scripts/ guard.
BUG TO FILE: lifecycle_cancel_message_timeout_below_the_floor_still_lets_the_cleanup_finish fails 3/3 alone on this Mac (on main too) with 'Error: step results', while CI passes. It is consistent, not load; find out why (macOS-specific timing or signal handling).
BUG TO FILE: native_checkout_mirror / native_setup_velnor_fetch a_hangup_interrupt_or_terminate_while_another_process_holds_the_mirror_lock_* flakes on main (1 of 2 runs), because it signals after a fixed sleep(1s). Wanted: wait for an observable lock-wait state before signalling.
3033 round 4 cross-model (Opus high): FAIL.
  F1 (medium): a stale slot file lets down() delete another job's veth and flows.
  F2 (low): clean_job drops stderr on timeout or too-large output.
  F3 (low): the conntrack row lacks an assert that the slot was reused.
  Q: conntrack under NET_LOCK has no deadline.
  Planned decisions:
  1. take_slot flushes the slot's conntrack under the lock before link add.
  2. down verifies ownership (netns velnor-job-R exists and its eth0 iflink equals the vjS ifindex) before delete or flush, and skips otherwise.
  3. Log the bounded stderr on the error paths.
  4. assert_eq!(reused, peer).
  5. tool() under NET_LOCK gets a 30 s deadline.
  Waiting on the Sonnet security verify, then one fix round.
BUG TO FILE (taskrock friction): squash-merging a stacked PR leaves the next PR dirty against main. Each step needs a manual rebase --onto, a range-diff check and a fresh verdict at the new head. Wanted: a taskrock command that restacks a stack after a squash merge and proves patch identity (range-diff '=') for the verdict carry-over.
- Bug: a fix-round agent created a worktree (velnor-wt-fr3-3238-m5k/) inside the main checkout, leaving it untracked there. Repro: the main checkout git status shows ?? velnor-wt-fr3-3238-m5k/. Clean up after aeb396da finishes.
- Bug: the shared REST budget (5000/h) ran out at 11:47Z with about 25 agents polling CI and PR state. #3258 covers GraphQL; this is the REST side. The fix direction is event-driven waits (gh event listen) instead of polling loops.
- Release-order friction: #3329 cut tools-v0.1.121 while #3313 (gate 0.1.121) was in review, forcing a re-pin to 0.1.122. Nothing reserves a helper version for an open gate PR.
- Bug: the merge-queue Cache job for #3297 (run 46258497704) failed "Check cache waste" only on "velnor-runner-attestation v0.1.0 compiled despite usable restored inputs", which dequeued an approved PR. The known waste false positive blocks the queue, not just PR CI.
- #3337 (prune drops bin-only checkout units; real redundant compile): parked fix at local branch fix/cache-waste-attestation 66df0eb051. Needs a test-plan review, then a builder under the heavy slot.
- #3269: drop the refusal-wording substring assertion at apart_lane.rs:147 and keep the typed refused_as_duplicate check (generator/TESTING.md:12 overrides the issue text), then reply on the Codex thread. #3286: get a retroactive test-plan review of run_cli_jit and a red/green with AdapterRegistry::empty(), then reply on the Codex thread. Both reviews were BLOCKED at 14:55Z by lock starvation, with no gates run; re-run the reviews after the lock frees. Clean the worktrees velnor-wt-3240-fix and velnor-wt-3071-fix (mbx clean under the lock, then git worktree remove and prune).
- Bug (taskrock 0.5.2): `pr status` reads only the first 100 check runs. On #3350 (116 check runs) it reported "unknown_state", then false check_failed (a superseded cancelled Required) and false "draft" blockers, while the PR was actually queued (AWAITING_CHECKS) and not a draft. Repro: `taskrock pr status https://github.com/tailrocks/velnor-new/pull/3350 --json` at 15:40Z. Wanted: paginate check runs, and judge Required from the latest suite.
- Bug (unknown cause): several agents report that their queued heavy.sh waiters ended with exit 144 before acquiring the lock (3347, A2-U0 spike, 3309), dropping their place in line. Investigate whether the harness kills long background commands; recommend detached runs with nohup for long queue waits.
