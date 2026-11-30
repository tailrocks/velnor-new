# A2: lane compile scope (design by tailrocks-architect, claude-opus-5-5, medium)

## Goal

On a one-package selection, the Docker lane compiles only what it tests. This is the owner requirement and #3248 finding r4729937804. It keeps the lane inventory guard, complete coverage and root exclusion. #2993 and #3222 fold in.

## Corrections to the plain "`-p` with selection ∩ lane packages" idea

1. Cargo refuses `--features f` on a package that lacks f. velnor-local has no `[features]`. The plan therefore emits qualified per-package flags (`--features P/f`), which the Cargo reference allows with `-p`.
2. `-p` changes feature unification. Siblings can enable a package's features under `--workspace`, for example `velnor-runner local-mode` gives `velnor-runner-host/local-mode`. Each package's qualified feature set must equal what it gets in a workspace build with the same flags. This needs `own_features`, a generalisation of `crates/velnor-rust/src/sibling_features.rs:11`.
3. The guard universe is U = S ∩ (lane.packages ∪ D), and only while S ∩ lane.packages ≠ ∅.
   - S is the selection.
   - D is the set of members whose own features differ between the lane flags and the root flags. In this repo D = {velnor-runner}.
   - On a velnor-local-only selection, U = {velnor-local}.

## Data shape

- `crates/velnor-model/src/cargo_scope.rs` (new) defines `CargoScope { targets: Workspace | Packages(BTreeSet<PackageName>), flags: All | Listed{no_default, features: BTreeSet<QualifiedFeature>} | Plain(LaneFeatures) }`, with `argv()` and `parse()`. `LaneKey` moves to the model, out of `root_jobs/lanes.rs:72-95`.
- `crates/velnor-rust/src/lane_scope.rs` (new, pure) defines `lane_runs(view, facts, root, selection) -> BTreeMap<LaneKey, LaneRun{Skipped | Runs{lane, root}}>` and `own_features(...)`.
- The rules:
  - None, or S ∩ lane.packages = ∅, gives Skipped (an empty output).
  - All gives Workspace plus Plain(flags), exactly today's behaviour.
  - Some(S) gives Packages(U) with qualified own_features.
  - An unsafe package name falls back to Workspace.
- The plan outputs `rust_<slug>_lane_<key>_scope` and `rust_<slug>_lane_<key>_root_scope`.
- Consumers:
  - The lane test step runs `cargo-nextest nextest run $LANE_SCOPE --locked …`.
  - The lane clippy and doc steps also use `$LANE_SCOPE`.
  - The guard runs `velnor-ci lane-guard --scope "$LANE_SCOPE" --root-scope "$LANE_ROOT_SCOPE" --filter … [--exclusive] [--except-binary …]`. Its old `--features`, `--all-features`, `--no-default-features` and `--workspace-features` flags are removed, with no shim.
  - Lane steps are gated on `scope != ''`. The skip notice is gated on `mode != 'none' && scope == ''`. This replaces `crates/velnor-render/src/gate.rs:368-382`.

## Files

- `crates/velnor-ci/src/nextest_list.rs:79-109`: `list` takes a scope instead of hard-coding `--workspace`. #2993 also lands here: `cargo_run::leave_cargo_run` is called at every cargo spawn.
- `crates/velnor-ci`: `lane_guard.rs:27-111`, `cli_args.rs:366-400`, `plan.rs:19-62`, `io/plan.rs:62-132`, `io/plan_request.rs`.
- `crates/velnor-rust`: `config_test_lane.rs:207-317` (commands carry `LaneKey`) and `:319` (#3222 `os` check), `lane.rs:136-154`, `required_size.rs:191-204`, `sibling_features.rs`, `root_jobs/lanes.rs:72-95`.
- `crates/velnor-model`: `plan.rs:243-262,310-318` (`GateNeed::LaneScope`, `LaneRootScope`), `plan_gate.rs:40-95`, plus an `Os` enum for #3222.
- `crates/velnor-render`: `cargo.rs:151-162`, `cargo_features.rs:15-92`, `steps_helpers.rs:66-72`, `gate.rs:368-382`.
- `crates/velnor-gen`: `helper_gate.rs:73-84`, `error.rs` (`LaneScopeHelperTooOld`).
- `generator/CONFIG.md:432-530`.

## Helper gate

- Add `LANE_SCOPE_HELPER = (0,1,122)` in `crates/velnor-model/src/test_lane.rs`, next to #3313's `APART_WASTE_HELPER`. It refuses any `[[test_lane]]` below 0.1.122, because an older plan would leave `$LANE_SCOPE` empty.
- It gets a separate constant and error from #3313's gate. The release marker is added at release preparation.
- It stacks on #3313: branch from `fix/issue-3256-apart-waste`, then `gh pr create --base fix/issue-3256-apart-waste`.

## Test plan (needs tailrocks-test-reviewer approval)

Why existing tests miss this:

- `crates/velnor-ci/tests/it/lane_guard.rs` fakes cargo-nextest, and the fake ignores `-p`, `--workspace` and feature validity.
- The generator tests assert filter text only (`lane_parallel_job/hosted_docker.rs:95-121`).
- The guard's default-listing-with-workspace-features case has no fixture (#3222).

Positive:

- P1 uses real cargo in the new `crates/velnor-ci/tests/it/lane_scope_compile.rs`.
  - The fixture is a three-member workspace: lib-a declares feature x, leaf has no features, and other is unrelated.
  - The test runs `velnor-ci plan` with a change in leaf only, then runs the generated guard and lane commands with the emitted scopes.
  - It asserts from cargo's `--message-format json` artifacts that no `other` or `lib-a` test target compiled, and that the exit code is 0.
  - Today's `-p leaf --features x` would exit non-zero, so this also proves correction 1.
- P2: a lib-a test gated on a feature that only a sibling enables is still listed in the narrowed scope (correction 2).

Negative:

- N1: an x-only test in a selected lane package, outside the filter, turns the guard red, naming "not selected".
- N1b: the same test in a co-selected member in D turns the guard red (correction 3).
- N2: an exclusive-filter test that is present in the default build but absent with the lane flags turns the guard red ("run by no job"). The test stays red with `--root-scope` narrowed, and it would fail if `--root-scope` were dropped. This is the #3222 fixture.
- N3: a change to `.velnor/rust-ci.toml` emits `--workspace` plus the plain flags for both scopes.
- N4: pinning 0.1.121 with any lane refuses `velnor-gen generate`, naming 0.1.122.
- N5: a selection that misses every lane package gives an empty scope, so only "Skip test lane" runs.

Also fold in:

- the #2993 test as written;
- the two #3222 `os` tests;
- the #3222 default-listing test.

## Done when

- `cargo nextest run --locked -p velnor-ci -p velnor-gen -p velnor-rust -p velnor-model -p velnor-render` passes, with P1, P2 and N1–N5 each shown red then green.
- `cargo run --locked -p velnor-gen --bin velnor-gen -- --root . check` exits 0. The regenerated sample `generator/samples/velnor-new` shows `$LANE_SCOPE` and no `contains(' -p `.
- On #3248 after adopting 0.1.122:
  - a velnor-local-only PR runs rust-lane-local-mode;
  - its compiled-unit report has no velnor_gen or velnor_ci unit;
  - Required is green.
- clippy `--workspace --all-targets -D warnings` and fmt `--check` exit 0. `scripts/check-helper-gates.sh` passes at release preparation.

## Risks

- **Ordering with #3269.** #3269 (#3240) changes `runs_apart(&RunnerLabel)`, which #3313 calls. The order is #3313, then #3269 rebased onto it, then A2 rebased. If #3269 is not ready in time, A2 goes first.
- **A0 (#3334) blocks the velnor-gen tests.** A2 rebases after it.
- **`own_features` may miss some unification cases**, such as `dep?/f` and build-dependency splits.
  - Tripwire: any listing difference between `--workspace` and the narrowed scope on `All`.
  - Fallback: Workspace for that lane.
- **The selection-based scope is weaker than today's.** An unselected package's feature-only tests are checked only on `All` runs. The reviewer should confirm this is acceptable under design rule 2.
- **Narrowed dependency features can differ from the root's.** A difference causes compile reds, never silent passes. Document this in CONFIG.md.
- **Unquoted `$LANE_SCOPE` depends on cargo-safe words.** The plan's `package_args` already ensures that. Check it against design rule 9.
