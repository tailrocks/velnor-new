# Homebrew M1 handoff

Checkpoint only. The owner stopped implementation. No feature branch was updated, no PR was merged for this handoff, and no experiment was restarted.

## Goal and decisions

Finish and close the work under [Velnor #3159](https://github.com/tailrocks/velnor-new/issues/3159) and [Jackin #1341](https://github.com/jackin-project/jackin/issues/1341) using Taskrock. Follow issue routing, exact-head checks and reviews, signed-off commits, and the repo's merge gate. The supervisor allows an advisory failure that the change did not cause once it is tracked and the decision is recorded in the PR. Review the required checks and actual scope rather than assuming every advisory failure qualifies. Use only the assigned Codex Luna, Terra, and Sol routes. Current plans and owner decisions are authoritative on GitHub.

The completed FAIL-path verifier [#3379](https://github.com/tailrocks/velnor-new/pull/3379) and the [Trial 2 archive](https://github.com/tailrocks/velnor-new/pull/3386) are on main. Trial 2's dispatch worked, but the fresh proposal read UNKNOWN and took no merge action. Cleanup completed. The lab quoting fix [#418](https://github.com/tailrocks/velnor-lab/pull/418) and bounded reread [#422](https://github.com/tailrocks/velnor-lab/pull/422) are merged. The lab Cache issue [#419](https://github.com/tailrocks/velnor-lab/issues/419) records real metadata rebuilds on otherwise unchanged Rust inputs and waits for the cache retention fix and a published patched helper.

[Owner #3387](https://github.com/tailrocks/velnor-new/issues/3387) chose one new real trial with the same predicates and a separate archive. Trial 3 was stopped before dispatch. Initial settings PATCH acceptance was unobserved, and scoped cleanup restored the baseline, including allow_auto_merge=false. No trial branch, ruleset, PR, or run was created. [#3388](https://github.com/tailrocks/velnor-new/issues/3388) stays claimed. [PASS verifier #3373](https://github.com/tailrocks/velnor-new/issues/3373) and [lab retirement #401](https://github.com/tailrocks/velnor-lab/issues/401) require the real Trial 3 PASS. Both past archives remain intact.

## Primary checkpoints

All refs in this table are at https://github.com/tailrocks/velnor-new.git. These branches are checkpoints without release tags or default-branch updates.

| Ref | Commit | Base and contents |
| --- | --- | --- |
| `refs/heads/checkpoint/homebrew-m1-20261130-zigbuild` | `1a5fdd9d58a24bfea732d7ef0915eb833da74b4c` | Main `2bb440ffd999dd1c85de4800c5cb174af769439f`. Exact tree `ffb4e8b4ee8513198262240662fbe57fb4207810` for #3166. The generated release workflow activates tracked lock-backed Zigbuild pins in a release-only named mise environment. The published feature PR [#3371](https://github.com/tailrocks/velnor-new/pull/3371) remains draft at its old head `6b4d00aae89eac19c54cf74f0b51e922aaa00944`. |
| `refs/heads/checkpoint/homebrew-m1-20261130-macho` | `3616805b8bb9f0092fe89e461340396f1a1db77e` | Parent is the Zigbuild checkpoint. #3168's 23-path Mach-O verifier and authentic binary fixtures, under `crates/velnor-ci/src/macho*` and `crates/velnor-ci/tests/it/data/macho/`. The original stacked branch is `feat/issue-3168`. |
| `refs/heads/checkpoint/homebrew-m1-20261130-cache` | `77e7a01817d58a32a4156ff763dac14ed1c27358` | PR [#3356](https://github.com/tailrocks/velnor-new/pull/3356) head `85b602f1019a1702a7ed089f9510d2c20ffa0424`. Parent checkpoint `0b10fd5e5385a3e620cd011670dc1c828fa01425` is the integrated source and regression tests. Tip adds the three unfinished debugger fixture edits, including canonical setup exports, exact Cargo JSON output, cold and warm records, and consistent cache-decision context. Keep the tip labeled unverified. |

Other existing delivery receipts are [Lab #422](https://github.com/tailrocks/velnor-lab/pull/422) at `85f49536838c971ce26a577f734e4dc3b2ffc087` in https://github.com/tailrocks/velnor-lab.git and [Taskrock #235](https://github.com/tailrocks/taskrock/pull/235), [#237](https://github.com/tailrocks/taskrock/pull/237), and [#239](https://github.com/tailrocks/taskrock/pull/239) at `e0b483a5a04616b4591927dc8f2b40aaf9c7a747`, `0fbddc22790ae7ee15dad922edeb5208777ef416`, and `f3074329155c28d65ee4120f9fdd74b033814457` in https://github.com/tailrocks/taskrock.git. No new code checkpoint was needed in those repositories or Jackin.

## Earlier alternatives

These are source commits, with no raw logs or patch bundles. Recover a variant by fetching its ref. They are superseded or unfinished and should not be merged as current work.

| Ref in velnor-new | Exact tip | Variant |
| --- | --- | --- |
| `refs/heads/wip/homebrew-m1-20261130-zig-pins` | `72bba636fe3382159ec7f4a4a34c509aad0e62bf` | Explicit root tooling pins and early sample migration. Parent `302360c5863518b4df1dfdf3a0e7ea21b555fa01` preserves the earlier staged state. |
| `refs/heads/wip/homebrew-m1-20261130-zig-nested` | `21d5aa73329afebc95f057e2a0d2ec496136a0ef` | Nested mise config and its local activation test. It lost tool activation when the Cargo wrapper returned to the checkout root. |
| `refs/heads/wip/homebrew-m1-20261130-cache-earlier` | `0d096614943228bc14acc2ee06317690231d402d` | Earlier cache provenance and fixture implementation recovered from its task stash. |
| `refs/heads/wip/homebrew-m1-20261130-tap-earlier` | `93d08472517837db51a979957ec503907947f217` | Earlier rejected tap verifier and test variant recovered from its task stash. |
| `refs/heads/wip/homebrew-m1-20261130-tap-seal` | `f3b510e95631c04b0d8b5e17ec456c2547f758c7` | Superseded verifier and continuation test-seal variant. |
| `refs/heads/wip/homebrew-m1-20261130-release-target-earlier` | `40441aad1beaf07c21d50cdd9cee825f7a26fb3e` | Earlier ReleaseTarget fixture repair. Current release target code already merged through [#3365](https://github.com/tailrocks/velnor-new/pull/3365). |

## Resume

1. With GitHub org access and Taskrock 0.5.x, run `taskrock ready https://github.com/tailrocks/velnor-new/issues/3159 --json --stacked` and the same for `https://github.com/jackin-project/jackin/issues/1341`. Reconcile existing claims and PR heads. Keep #3373 and #401 blocked until there is actual PASS evidence.
2. For #3166, fetch the Zigbuild ref, inspect the exact tree, and reconcile the already published feature branch without rewriting it. The unresolved local gate is the fresh isolated full audit build and `velnor-ci inputs audit --root .`. The old mixed target failed stale/missing dep-info, the dedicated fresh no-feature Clippy passed, and the fresh build was stopped before audit. Finish the separate x64 extracted archive check and the issue's exact-head local and hosted draft gates before requesting review. Historical exact-tree scoped tests each passed; the combined run repeatedly hit the unchanged drift timeout. `git diff --check` against the checkpoint base also reports a trailing blank line in the recorded sample Nextest file; the checkpoint preserves it.
3. For #3337, start with the managed named fixture at the cache checkpoint. Compile and run `cargo nextest run --locked -p velnor-ci --profile ci -E 'test(=cache_prune_fresh::binary::managed_mirror_named_binary_metadata_remains_fresh_after_restore)' --no-tests fail`. Before the last three edits, package check, dep-info-only and ChangedConfig passed. The named fixture failed with missing provenance on aliased TMPDIR; canonical TMPDIR produced managed proof. The old warm-only record made prune a no-op. The final edits were interrupted during compilation. Managed grouped proof, failure of a later audited pass, actual same-lock attestation archive restore, complete gates and hosted exact-head CI are unfinished.
4. After actual #3166 merge, carry #3168 onto that base. Its focused tests and independent source controls passed on the earlier stacked tree. Then use the actual merged release generator SHA for #3171; its claimed stack has no substantive local edits. Recheck Trial 3 prerequisites before a new dispatch and follow the preregistration and owned cleanup.

From a fresh checkout:

```sh
git clone https://github.com/tailrocks/velnor-new.git
cd velnor-new
git fetch origin refs/heads/checkpoint/homebrew-m1-20261130-zigbuild
git switch --detach FETCH_HEAD
export MISE_TRUSTED_CONFIG_PATHS="$PWD"
mise install --locked
mise exec -- mbx doctor
```

Use repo-pinned Rust, mise, MBX and Nextest. Bun is required for the verifier and the adjacent cold-proof driver. The driver is the preserved scratch tool with its repository location parameterized. It needs Ubuntu 24.04 Docker images for both architectures, release dependencies and an empty destination per job. From a checkout of the Zigbuild ref, set `VELNOR_MANAGER_APPROVED_SNAPSHOT` to the new exact commit, set `VELNOR_COLD_OUT` to a new outside-repo directory, then run the driver with `--run <sha> <job>`. The x64-only optional `VELNOR_COLD_X64_CPUSET=0-3` worked after an emulated linker stall. The checked candidate's SHA will change on a new signed head; do not claim the old proof attested the replacement SHA. Use the existing App and lab secret names from [Owner #396](https://github.com/tailrocks/velnor-lab/issues/396) for authorized lab use. No credentials are in this handoff.

## Cold proof receipt

All four exact builds and separate same-store replays succeeded on the **historical local snapshot** `e210680e65ffda8bf3d2a4c0e6babac5d2cafdfa`, whose tree equals the Zigbuild checkpoint. Cold hits and loaded predictions were zero. These are observed results, not a new run of the checkpoint. Binary archives and build logs are disposable and are not uploaded. Generated evidence can be recreated with the driver.

| Job suffix | Stored bytes | Cold unconsulted | Replay lookups/hits/predictions | Archive SHA-256 |
| --- | ---: | ---: | --- | --- |
| velnor-ci Linux arm64 | 433267479 | 185 | 185/185/185 | `23c9910e09a25762a4c22f397e10ae56f03e2a42050091b960cd4aca6d0bffd4` |
| velnor-gen Linux arm64 | 239434860 | 116 | 116/116/116 | `7ad5f6fed99e3e53cd93abc265e77f8ed768c003ca02216b6635c05b45e7eeb4` |
| velnor-ci Linux x64 | 435694085 | 186 | 186/186/186 | `435734b6c719667fc1100a2dc27bfbafdeee6f7e607af1a121399a58cd886ab3` |
| velnor-gen Linux x64 | 233501738 | 114 | 114/114/114 | `24f0ab1fecda16164f7071ab8f7a04024904d76fb09aca5575a5cf6df5fa9bf7` |

The successor needs ordinary GitHub read access to the repositories and project. Further CI, PR, or lab changes require the corresponding owner permissions. The checkpoint writer verified remote receipts with current org access; the successor account was not tested.

`trial3-preflight.sh` is the preserved partial startup and cleanup launcher from the interrupted third attempt. It is an administrative lab script that can change settings and dispatch a workflow. Inspect it against the current issue and preregistration before any future authorized execution. It does not implement the full trial and was not run as part of this handoff. The three local paths are parameters.

## Additional prototype found during cleanup

The explicit tool-argument activation prototype is available at
`refs/heads/wip/homebrew-m1-20261130-zig-explicit-tools`, commit
`bb000e7ede88822a2df4a2e7b01b53e013ad51c3`. Its tree exactly matches the staged
`velnor-3166-round2-record-fix` worktree. It uses the published nested prototype as
its parent and preserves the earlier renderer, assertions and generated workflow.
The primary checkpoint still uses the named mise environment. No tests were rerun
on this prototype.

The old mixed merge at `.goals/homebrew-m1-work/velnor-3166-round2-proof`
was retained for the local owner because its merge includes runner ZIP work of
uncertain ownership. Its staged tree differs from the explicit-tools checkpoint in
four files only. The difference is two duplicate Zigbuild assertions and the
earlier tap verifier and tests. The successor can resume Homebrew work from the
published refs without that worktree. The local owner can inspect the mixed merge
before removing it.

A separately published snapshot also preserves that mixed staged tree exactly.
The ref is `refs/heads/checkpoint/homebrew-m1/velnor-3166-round2-proof`, commit
`ba1eb9c61ce1c287576e88f86932bc4e60ffd338` in the same repository. Its parent is
the original HEAD `b6e77f6dab06c7b11da8b13b124f28cc7dd57092`. The interrupted
merge's other input was `3e82579df312094e06860ccc2f7058ae069e853a`. GitHub
returned the exact staged tree `6e4a89dd7c99ab59e36982857d15098e416c98b0`.
Use the explicit-tools ref for the standalone prototype.

## Integration status after the delivery pass

Implementation remains stopped. GitHub advertised Velnor `refs/heads/main` at
`bd1ca8c95c4b0390c8e7399bb131a6517e6984dd`, the existing merge of the Trial 2
archive. [Lab run 46373711533](https://github.com/tailrocks/velnor-lab/actions/runs/46373711533)
is complete with conclusion `failure` at workflow SHA
`3eb7869bbaf0a273cae5567fa989ea9769bcf708`. The archive is under
`docs/research/tap-pr-update/trial-2/` on Velnor main. Trial 3 remains pending.
Lab main and Taskrock main retain the existing deliveries above. No new feature
merge, release or dispatch occurred in this delivery pass.

- **Zigbuild #3166.** [PR #3371](https://github.com/tailrocks/velnor-new/pull/3371)
  is a draft at `6b4d00aae89eac19c54cf74f0b51e922aaa00944`. The most recent
  Required result on that head failed and Rust was skipped. The blocking review
  on that head flagged the generator test checkout helper. The newer Zigbuild
  checkpoint diverges from the feature head and still needs the local gate and
  the issue's exact-head proof before a PR branch update. Preserve both histories
  and use a new, clearly named integration branch if updating the existing branch
  would require a force push.
  [Required run](https://github.com/tailrocks/velnor-new/actions/runs/46363467751/job/141663639329) ·
  [Review thread](https://github.com/tailrocks/velnor-new/pull/3371#discussion_r4734629833)
- **Cache retention #3337.** [PR #3356](https://github.com/tailrocks/velnor-new/pull/3356)
  is blocked at `85b602f1019a1702a7ed089f9510d2c20ffa0424`. DCO passed. Rust
  and Required failed. The Rust job reported failures in the Nextest-config
  tests for the two-second default and macOS ARM64 tier. The checkpoint can
  fast-forward the PR head after source verification. Its final managed-mirror
  fixture changes did not reach test execution, and the patched-helper
  same-lock cache proof is still outstanding.
  [Rust job](https://github.com/tailrocks/velnor-new/actions/runs/46356700815/job/141642494877) ·
  [Required job](https://github.com/tailrocks/velnor-new/actions/runs/46356700815/job/141644478021)
- **Stack.** Mach-O #3168 is recoverable from the published checkpoint.
  Its existing feature branch diverges from the checkpoint. Verify it on the
  approved Zigbuild base before opening the stacked PR. #3171 requires the
  actual #3166 merge SHA for its preregistration.

Velnor main requires the normal squash merge queue, a successful Required check,
and resolved review threads. The repository currently enables automatic
source-branch deletion. Before queueing an eligible PR, confirm the normal merge
path will preserve its source branch. No merge was queued and no repository
setting was changed. The successor should fetch the cache and Zigbuild refs and
start with the pending proofs in **Resume** before moving either PR head.

The separate supervisor handoff is also retrievable at
`refs/heads/checkpoint/homebrew-m1/supervisor-handoff`, commit
`910879ade32b21bc43473a8a01e982d76961d0fc` in Velnor. Use its snapshot index
for historical worktree recovery. Both previously retained handoff worktrees
were gone when this pass rechecked them. The remaining runner review worktree
is outside the Homebrew task scope.
