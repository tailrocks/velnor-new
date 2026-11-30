# A2 revised design: lane compile scope (tailrocks-architect, claude-opus-5-5, medium; revision after the test-plan review)

Goal-manager decisions:

- Release 0.1.122 with #3313 alone, as soon as #3334 merges and #3313 rebases green.
- A2's gate is `LANE_SCOPE_HELPER = (0,1,123)`. It ships in 0.1.123, together with #3347 (the routing generator task).
- A2 branches from main after #3313 merges.
- #3248 adopts 0.1.123, because its selected-work finding needs A2.

## 0. Why the guard must narrow too

#3248 run 46222128635 shows the cost. With a cold lane cache, Test took 7m04s, almost all of it compiling the workspace test binaries. The guard took 28 s, reusing those binaries.

Narrowing only the run step would move those 7 minutes into the guard's `--workspace` listings (`crates/velnor-ci/src/nextest_list.rs:79-109`), compiled under both feature sets. So that option is rejected.

The fact the design rests on: whether a test exists depends only on its own package's features (`cfg(feature)`, `required-features`). So only Δ = {q : W_lane(q) ≠ W_root(q)} can hold lane-only tests.

## 1. Data shape

These go in `crates/velnor-model/src/cargo_scope.rs` (new):

- `CargoWord(String)` matches `^[A-Za-z0-9_][A-Za-z0-9_+.-]*$` and is ASCII only. `parse()` returns `Result<_, UnsafeWord>`.
- `QualifiedFeature { package: PackageName, feature: CargoWord }`.
- `CargoScope` has two forms:
  - `Workspace(LaneFeatures)`: today's behaviour.
  - `Packages { packages: BTreeSet<PackageName>, features: BTreeSet<QualifiedFeature> }`. Its argv is `-p a -p b --no-default-features [--features a/x,c/y]`.
  - It has `argv()`, `words()` and `parse()`.
- `LaneKey(u16)` is the index in `config.test_lanes`, so lanes get no slugs and no collisions.
- `FeatureKey(u16)` is the index of the distinct normalized LaneFeatures, in config order.
- `Fallback` is one of `SelectsAll | Resolver1 | UnsafeName(String) | Inexpressible(QualifiedFeature) | Unmodelled{package, construct}`.
- `Construct` is one of `BuildDepOnMember | TargetSpecificMemberDep | RenamedMemberDep | ProcMacroMember | MemberDepWithoutManifest | UnknownFeatureValue | PatchedMember`.

Terms:

- **S** is the selection.
- **L** is `lane.packages`.
- **W_C(q)** is the set of own features member q gets in a `--workspace` test build with flags C, with all dev-dependencies active.
- **Δ** is as defined in section 0.
- **C(S)** is S plus its transitive member dependencies (normal and dev).

Rules:

- **Run scope.** R = S ∩ L, emitted as `Packages(R)` qualified with W_lane over R's member closure. It is empty when R = ∅.
- **Check scope** (guard, lint and doc, per FeatureKey). K = Δ ∩ C(S), in a lane-qualified and a root-qualified variant. It is empty when K = ∅.
  - Closes D2: a manifest sends feature requests only to its own dependencies, and a changed manifest selects its own package.
  - Closes D3: K is independent of L.
- **All, or any fallback** (D4): Workspace, which is today's behaviour. The scheduled full run is the backstop.
- **Equality check before narrowing.** Compute N(q) on the narrowed graph. If N(q) ≠ W(q) for any closure member, fall back with Inexpressible.
- **Example, a velnor-local-only selection in this repo:**
  - R = {velnor-local} with an empty qualified set, and K = ∅.
  - The run step becomes `-p velnor-local --no-default-features`.
  - The guard prints "nothing to check" and does not call cargo.
  - Lane lint and doc are left out, and the summary gives the reason (design rule 7).

Plan outputs are passed through `env:` and never interpolated:

- `rust_<slug>_lane_<i>_run`
- `rust_<slug>_features_<j>_check`
- `rust_<slug>_features_<j>_check_root`

Gates:

- The test step runs when `run != ''`.
- The skip notice shows when `mode != 'none' && run == ''`.
- The guard runs when `run != '' || check != ''`. This closes a gap: today a velnor-runner-only PR skips the guard.
- Lint and doc run when `check != ''`.
- audit and saveable move from `contains(' -p …')` to the `run` gate.

The guard invocation becomes `velnor-ci lane-guard --scope "$CHECK" --root-scope "$CHECK_ROOT" --filter … [--exclusive] [--except-binary …]`. The flags `--features`, `--all-features`, `--no-default-features` and `--workspace-features` are deleted.

## Files

- **velnor-model:**
  - `cargo_scope.rs`;
  - `plan.rs:243-262,310-318`, adding `GateNeed::LaneRun(LaneKey)` and `LaneCheck(FeatureKey)`;
  - `plan_gate.rs:40-95`, dropping the lane packages branch of `PackageArgs`;
  - `test_lane.rs`, adding `LANE_SCOPE_HELPER`;
  - the `Os` enum (#3222);
  - lane feature names validated as `CargoWord` at load.
- **velnor-rust:**
  - `feature_resolve.rs` replaces `sibling_features.rs`, and `harness.rs:36` migrates to it, which also fixes `dep?/f`;
  - `lane_scope.rs` is new and pure: Δ, C(S), scopes and fallbacks;
  - `config_test_lane.rs:207-317`: commands carry keys;
  - `config_test_lane.rs:319`: the os check;
  - `lane.rs:98,136-154`;
  - `required_size.rs:191-204`;
  - `root_jobs/lanes.rs:72-95`: keys instead of slugs.
- **velnor-ci:**
  - `plan.rs`, `io/plan.rs:62-132`, `io/plan_request.rs`;
  - `lane_guard.rs`: listings take a CargoScope, and an empty scope means "nothing to check";
  - `nextest_list.rs`: `leave_cargo_run` (#2993);
  - `cli_args.rs:366-400`.
- **velnor-render:** `cargo_features.rs`, `cargo.rs:151-162`, `gate.rs:368-382`, `steps_helpers.rs`.
- **velnor-gen:** `helper_gate.rs`, `error.rs` (`LaneScopeHelperTooOld`).
- **Elsewhere:** `generator/CONFIG.md:432-530`, the regenerated samples, and `.config/nextest.toml`.

## 2. Test plan

### Harness

The real-cargo tests live in `crates/velnor-ci/tests/it/lane_scope_compile.rs`. The precedent for real cargo is `audit::groups::a_real_grouped_build_passes_the_audit`, which runs under a 30s/1 override. What is new is running cargo-nextest inside nextest.

- **Fixture:** a temp-dir git repo with no external dependencies and a committed Cargo.lock.
- **Planning:** the real loader, then the real `velnor-ci plan` CLI with an event file.
- **Commands:**
  - Take the `run:` lines from `velnor_gen::expected_files`.
  - Strip the `. "$VELNOR_EXEC" run -- ` prefix, as `lane_guard_generated.rs` does, and run each line through `sh -c`.
  - Put the binary under test on PATH as `velnor-ci` through a symlink.
  - Run a step only when `gh_expr::evaluate` finds its `if:` true.
- **Environment:** start from `env_clear` and add back only PATH, HOME, RUSTUP_HOME, CARGO_HOME, RUSTUP_TOOLCHAIN, CARGO_NET_OFFLINE=true, CARGO_BUILD_JOBS=2, TMPDIR and MBX_CACHE_DIR=<tmp>/mbx.

### Tests

Each row gives the scenario, then the break that must turn it red.

| Id | Scenario: expected result | Break that must turn it red |
|---|---|---|
| P1 | leaf (lane, no features) depends on lib-a (declares `x`, carries a `#[cfg(test)] compile_error!` sentinel); `other` has an unconditional `compile_error!`; lane `["x"]`, root `["x","t"]`; change in leaf. Every gated step exits 0, ≥1 test ran, and leaf's `assert!(lib_a::X_ON)` passes | (a) run scope set to `--workspace`; (b) unqualified `--features x`; (c) empty qualified set; (d) K = C(S) |
| P1b | Qualified feature targets a transitive-only member: Workspace fallback and green, or the feature arrives, per spike c3 | Remove the Inexpressible check |
| P2 ×3 | Differential oracle per flag mode (plain; all; no_default plus features). Fixture constructs: sibling request, dev-dependency request, renamed dependency, `dep?/f`, build-dependency on a member, and a second workspace with resolver = "1". For each single-member selection, the narrowed `nextest list` equals `list --workspace` restricted to the scope, or the plan falls back with the expected Construct. For the every-member Some-selection, the packages whose workspace-lane and workspace-root listings differ are ⊆ K | (1) `dep?/f` treated as `dep/f`; (2) dev-dependency requests ignored; (3) resolver-1 fallback dropped |
| N1 | x-only test in a selected lane package in Δ, outside the filter: red "not selected"; pair inside the filter: green | K = ∅ always |
| N1b | Same test in a co-selected Δ member outside L: red; counter, not selected and not in C(S): green | (red) K = Δ∩R; (counter) K = Δ |
| N2a | Exclusive lane; test present with the root features, absent with the lane features, matching F: red "run by no job" | Dropped listing uses `--scope` instead of `--root-scope` |
| N2b | Test present in both builds, outside the filter: green | Default listing built without the root qualified features |
| N3 | `.velnor/rust-ci.toml` changed: run, check and check_root are all `--workspace …` (through the plan CLI) | Config change mapped to Some |
| N4 | velnor-gen, non-exclusive inline lane at 0.1.122: refused with LaneScopeHelperTooOld naming 0.1.123. Accepted at 0.1.123 with a lane; accepted at 0.1.122 with no lane. Bump the lane fixtures at 0.1.93/0.1.108/0.1.119 | Delete the gate |
| N6 | Some-selection missing the Δ package (not in C(S)): green; All: red for the same test | (Some) K = Δ; (All) All narrowed |
| N7 (D2) | leaf's manifest gains `lane-f = ["lib-a/x"]`, lane `["lane-f"]`; lib-a unselected with an x-only test outside the filter: red naming lib-a; pair inside the filter: green | K = Δ∩S |
| EB | `--except-binary` lane-only test in the excepted binary: not reported; the same in another binary: reported | Drop the except clause from the narrowed listings |
| P3 | Δ member outside L, co-selected: no `lib_d-*` test executable in target/debug/deps after the run step; one exists after the guard | Run scope = R ∪ K |
| 2L | Two inline lanes with the same features and different packages; S hits only lane 2 and K ≠ ∅: lint and doc gates are true, and the per-lane run outputs are distinct | Lint gated on lane 1's run |
| SH | Hostile package and feature names (`*`, space, `;`, `$(`, leading `-`/`+`/`.`, non-ASCII): `sh -c 'printf "%s\n" $RUN'` gives argv() or Workspace. A hostile lane feature in the config is refused at generate, naming `test_lane.features` | Skip CargoWord validation |
| GS | `crates/velnor-gen/tests/it/feature_lane_scope.rs` migrated to the new outputs (real `gh_expr::evaluate`) | Test step gated on check |

### Carried over

- **`lane_guard_generated.rs`:** keep the parse contract on `--scope`/`--root-scope`. Break: rename the flag in render.
- **#2993 test:** keep as written. Break: remove `leave_cargo_run` at the list spawn.
- **#3222 os tests:** keep, and add two assertions:
  - a non-exclusive lane on another OS is accepted;
  - an omitted os means linux, and is refused on a macOS root, naming `test_lane.os`.

  Break: delete the os check.
- **Fake cargo-nextest:** keep it only for exit 23, garbled JSON, and the ignored-test exemption.
- **Delete:** `it_runs_three_lists_with_the_expected_arguments` and `all_features_reaches_the_feature_and_selected_lists`.

## 3. U0 spike (throwaway worktree; nothing kept)

1. Create the worktree and check the toolchain:
   - `git worktree add <scratch>/a2-spike origin/main`
   - `export GIT_OPTIONAL_LOCKS=0 MISE_TRUSTED_CONFIG_PATHS=$PWD; mise install`
   - Check that `type -a cargo | head -1` is under `mise/command-wrappers/bin/`, and that `mbx doctor` passes.
2. Write a scratch `tests/it/lane_scope_spike.rs`. It writes the P1 fixture to a temp dir and runs the probes below with the cleared environment, recording the exit code, stderr and wall time of each:
   - c1: `-p leaf --features x` is refused;
   - c2: `-p leaf --no-default-features --features lib-a/x` is accepted (direct dependency);
   - c3: the same through a transitive-only member;
   - c4: a dev-dependency-only member;
   - c5: `-p a -p b --features f` where only a has f;
   - c6: renamed dependency, `rename/x` against `real/x`;
   - c7: `--workspace --features f` turns f on for every member that declares it;
   - c8: `cargo -Zfeature-unification` on 1.100.0 is refused;
   - c9: `type -a cargo` inside the child, and whether `<tmp>/mbx` is populated.
3. Add a temporary `.config/nextest.toml` override for both `default` and `ci`, ahead of the velnor-ci 2 s fallback: `filter = 'package(=velnor-ci) and test(/^lane_scope_spike::/)'`, `slow-timeout = { period = "60s", terminate-after = 1 }`.
4. Run from an archive:
   - `cargo nextest archive -p velnor-ci --archive-file $T/a.tar.zst`
   - `touch $T/mark`
   - `cargo nextest run --archive-file $T/a.tar.zst --extract-to $T/x --workspace-remap $PWD -E 'test(/^lane_scope_spike::/)' --no-capture`
   - Repeat the run with plain `cargo nextest run`.
   - Pollution check: `find "${MBX_CACHE_DIR:-$HOME/.cache/mbx}" -newer $T/mark | wc -l` must print 0.
5. Expected timings:
   - each cold fixture `nextest list`: about 2–4 s;
   - probes c1–c9: about 20–30 s;
   - archive: about 1–3 min warm;
   - whole spike: about 45 min of agent time and about 5 min of the heavy slot.

   Afterwards, remove the worktree and prune.
6. For the kept tests, add a nextest override `package(=velnor-ci) and test(/^lane_scope_compile::/)` with `30s`, `terminate-after = 2`, in both profiles, ahead of the fallback. Also add the #3333 inventory row `package(=velnor-ci) and test(/^lane_scope_compile::/)\t-\t30s\t2\t-` to `APPROVED_DEFAULT_TIMEOUTS` in `crates/velnor-gen/tests/it/nextest_repo_config.rs`, in #3334's final format and only after #3334 merges.

## 4. Units

Builder: tailrocks-systems-engineer (Sonnet, medium). Each unit stacks on the one before.

| Unit | Work | Gate | Builder time |
|---|---|---|---|
| U0 | Spike | Probe report; pollution 0 | about 1 h |
| U1 | Model types | velnor-model, SH | about 1 h |
| U2 | `feature_resolve` and `lane_scope` (pure); harness migration | velnor-rust suite | about 3 h |
| U3 | Plan outputs and `required_size` | N3, SH | about 2 h |
| U4 | Guard and `nextest_list` | N1, N1b, N2a/b, N6, N7, EB, fake-process tests | about 2 h |
| U5 | Render, gen, helper gate, os, CONFIG.md, samples | N4, GS, 2L, P1, P1b, P3, P2, `velnor-gen check` | about 3 h |
| U6 | nextest.toml and inventory, after #3334 | nextest_repo_config | about 0.5 h |
| U7 | Evidence on #3248 after 0.1.123 | A velnor-local-only PR: the lane compiles no velnor_gen/velnor_ci unit, Required green, before/after for cold and warm | — |

Totals: about 13 builder-hours plus review, about 3 h of heavy slot.

## 5. Risks

- **Feature-variant cache misses.** `-p` changes third-party dependency unification, which may show up in the Cache check or as slower warm runs. Measure it in U7.
- **New cost.** A PR that selects only a Δ member outside L (for example velnor-runner) now runs the guard, compiling its tests twice, where today it silently skips it. Accepted, because it closes a correctness gap. Measure it.
- **Unmodelled features.** Third-party features or `links` metadata that change which tests exist are not modelled.
  - Tripwire: a P2 difference, or a scheduled full run that goes red while PRs were green.
  - Response: add a Construct and fall back for it.
- **Spike c3/c6 refusal.** If either probe is refused, only the fallbacks widen.
- **#3269 order.** #3313, then #3269 rebased, then A2.

## Plan amendments, round 2 (tailrocks-test-reviewer, claude-sonnet-5-5, high; goal manager accepts all of them)

1. U6 merges into U4. The nextest.toml override and the #3333 inventory row land in the first unit that adds a real-cargo test. The row goes before the velnor-ci fallback, in both the default and the ci profile. Its timeout comes from the U0 measurement, not a fixed 30s/2.
2. LaneScopeHelperTooOld fires for any test lane. Add an exclusive-lane case that is refused at 0.1.122 and accepted at 0.1.123. List the lane-fixture bumps per file. State which commit APART_WASTE_HELPER (the 0.1.122 gate) comes from: #3313's landed commit.
3. U0 records the result of c3:
   - if c3 is refused, keep P1b, with its break being the removal of the Inexpressible check;
   - if c3 is accepted, drop P1b.
   Either way, Inexpressible is exercised by the default-features construct in item 4.
4. P2 fixture additions:
   - A dependency member with a default feature that gates a test, reached through a `default-features = false` edge. Run it in plain mode and in no_default plus features.
   - Change the type to `Inexpressible{package, reason}`.
   - Give `dep?/f` two variants, "dep not otherwise enabled" and "dep enabled", so that break (1) changes a listing.
5. SH gets exact expectations: a safe name gives exactly the argv() words; a hostile name gives exactly the Workspace words, with UnsafeName. The single break site is `CargoWord::parse`, used by both the load check and the resolver.
6. Drop the N1b counter-case, which duplicates N6's Some half. Keep both halves of N6.
7. In N7, the root features exclude lane-f and x, so lib-a is in Δ.
8. U0 additions:
   - run the archive step under `--profile ci` too;
   - verify that the test finds the extracted, remapped velnor-ci binary and not a stale CARGO_BIN_EXE path;
   - c10: run the existing `velnor-ci lane-guard`, with its old flags, against the fixture inside nextest; this proves the nested real-binary plus real-nextest spawn, together with leave_cargo_run;
   - a probe for weak `dep?/f` against a member that is not otherwise enabled;
   - a probe for a `default-features = false` closure member under `--no-default-features`.
9. U0 measures a P2-sized workload (about seven narrowed lists plus the workspace lists, per mode) under full-suite parallel load at `test-threads = num-cpus`. The override, and possibly `threads-required` as in the crates_mirror row, is derived from that measurement.
