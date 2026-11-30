# A2 test-plan review: tailrocks-test-reviewer (claude-sonnet-5-5, high). PLAN: CHANGES_REQUIRED

## Design problems

- **D1: one $LANE_SCOPE conflates two scopes.**
  - Problem: co-selecting a D member (velnor-runner) makes the lane compile a package whose tests it does not run.
  - Fix: split the lane RUN scope (S ∩ lane.packages) from the CHECK scope used by the guard and by lint/doc.
  - `own_features` must cover the workspace dependencies of the scope, not only its members. In the #3248 shape the feature lives in the dependency velnor-runner, not in velnor-local.
  - P1 must prove Cargo's rule for `--features dep/f` when dep is not a dependency of a selected package.
- **D2: selection gap.**
  - Problem: a leaf manifest change that adds `lib-a = { features = ["x"] }` changes lib-a's tests, but lib-a is not selected. The narrowed guard is then silent where today's `--workspace` guard catches it.
  - Fix: extend U to the packages that receive feature requests from selected packages, with a test, or have the owner accept the gap explicitly.
- **D3: lint/doc dedup regresses.**
  - Problem: clippy/doc steps are emitted once per feature set, from the first lane only, so they cover only the first lane's packages and are skipped when its scope is empty.
  - Fix: use a union scope for the deduplicated steps.
- **D4: own_features re-implements the Cargo resolver.**
  - Problem: a miss yields fewer tests and a pass, which is silent.
  - Fix: fall back to Workspace for any unmodelled construct and for resolver 1, backed by the P2 oracle.
- **D5: the helper gates overlap.** `LANE_SCOPE_HELPER` and `APART_WASTE_HELPER` are both 0.1.122, so N4 must assert the new `LaneScopeHelperTooOld` variant with a non-exclusive inline lane. N4 also needs pairs: accepted at 0.1.122 with a lane, and accepted with no lane at 0.1.121. Existing lane fixtures at 0.1.93/0.1.108/0.1.119 must be bumped.

## Test changes

**P1** (real cargo; a new test class with no precedent in the repo, so spike it first):
- Observe through sentinels: `#[cfg(test)] compile_error!` in lib-a's tests and an unconditional `compile_error!` in other, plus a leaf test `assert!(lib_a::X_ON)`. Assert that at least 1 test ran.
- Take the commands from the real generated workflow (`velnor_gen::expected_files`) and the real `velnor-ci plan` outputs. Run them through `sh -c` with the plan's output env.
- Use the real loader on the fixture.
- Hermetic setup: `env_clear()` with an allowlist (PATH, HOME, RUSTUP_HOME, CARGO_HOME, RUSTUP_TOOLCHAIN, CARGO_NET_OFFLINE=true). The fixture has no dependencies and a committed Cargo.lock.
- Spike it under the mise/mbx cargo wrapper: offline, from a temp dir, without polluting the mbx store, and from a nextest archive. Record the wall time.

**P2** becomes a differential oracle:
- Check: `nextest list` over the narrowed scope must equal `nextest list --workspace` restricted to the scope's packages.
- Flag matrix: plain features, all_features, and no_default plus features.
- Fixture coverage: a sibling feature request, a dev-dependency, a renamed dependency, `dep?/f`, a build-dependency, and resolver = "1".
- For each construct, the result must be equal or fall back to Workspace.

**N1** becomes real cargo and is paired with a stays-green case. **N1b** stays on real cargo, plus the counter-case "D member not co-selected".

**N2** splits in two, both on real cargo:
- (a) dropped check: an exclusive-filter test present in the default build but absent with the lane flags. It stays red with `--root-scope` narrowed and goes wrong if `--root-scope` is dropped.
- (b) the #3222 default listing: a test present in both builds, outside the filter, is green. Removing the root features makes it falsely red.

**N3** runs through the velnor-ci plan CLI.

**N5** is dropped. Migrate `crates/velnor-gen/tests/it/feature_lane_scope.rs` (real `gh_expr::evaluate` of the `if:`) to the `_lane_<key>_scope` outputs instead.

**Add:**
- **N6:** a Some-selection that misses the package is green. An All-selection is red for an unselected package's feature-only test.
- **Except-binary pair** on real nextest.
- **Shell-inertness:** hostile package and feature names (glob characters, spaces, `;`, `$(`, a leading `-`/`+`/`.`, non-ASCII). Evaluate `$LANE_SCOPE` through real sh and get either the intended words or a safe Workspace. Plain flags must be shell-safe too.
- **Two lanes:** same features, different packages, with the selection hitting only lane 2. Clippy/doc must still cover lane 2. Colliding slugs must get distinct `LaneKey`s.
- **P3, the D-split:** when a D member outside lane.packages is selected, the run scope excludes its test targets (compile_error sentinel) while the guard still lists it.

**Drop or rewrite:**
- Drop `it_runs_three_lists_with_the_expected_arguments` and `all_features_reaches_the_feature_and_selected_lists`, which pin call sequences.
- `lane_guard_generated.rs`: keep the parse contract, moved to `--scope`/`--root-scope`.
- Migrate the other `lane_guard*` fixtures.
- The fake cargo-nextest remains only for process-level failures: exit 23, garbled JSON, the ignored-test exemption.

## Process

- **#2993 test:** keep it as written. It proves only the nextest-list spawn site.
- **#3222 os tests:** keep them, plus two assertions: a non-exclusive lane on another OS is accepted; an omitted os means linux and is refused on a macOS root. The error names `test_lane.os`.
- **Red/green breaks:** state the exact recorded break for each test.
- **Timeouts:** add `.config/nextest.toml` overrides for the slow real-cargo tests, plus the matching #3333 inventory update. velnor-ci has a 2 s fallback.
