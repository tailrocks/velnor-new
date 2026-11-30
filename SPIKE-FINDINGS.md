# A2 U0 spike: findings so far (handoff checkpoint 2026-11-30, INCOMPLETE)

Throwaway worktree from origin/main 031e11f81f (tool: cargo 1.100.0, cargo-nextest 0.9.152, 18 cpus).
Scratch test: crates/velnor-ci/tests/it/lane_scope_spike.rs (+ `mod` line in main.rs, + 60s/1 override
for `lane_scope_spike::` in .config/nextest.toml, both profiles). Raw data: spike-data/*.tsv
(probes.plain.tsv = plain `cargo nextest run`; p2_*.load.tsv = P2 workload under the full-suite ci run).

## Probes (plain `cargo nextest run`, cleared env, fixture lists via `nextest list --message-format oneline`)
| probe | result | note |
|---|---|---|
| c1 `-p leaf --features x` | REFUSED exit 101, 0.4s | stderr excerpt captured was only mbx setup noise; cargo's own message not recorded |
| c2 `-p leaf --no-default-features --features lib-a/x` | ACCEPTED 1.1s | direct dep |
| c3 same via transitive-only member (`-p far`) | REFUSED 0.2s: "the package 'far' does not contain this feature: lib-a/x" | **c3 refused: KEEP P1b** (Inexpressible exercised) |
| c4 dev-dependency-only member | ACCEPTED 1.4s | |
| c5 `-p lib-a -p other --features x` | ACCEPTED 1.1s | x only on lib-a; also ACCEPTED with `lib-a/x` |
| c6 renamed dep | `rename/x` ACCEPTED; `lib-a/x` REFUSED ("ren does not contain this feature: lib-a/x") | qualifier must use the dependency's rename key |
| c7 `--workspace --features x` | ACCEPTED 2.4s | a_x_only appears; others unaffected; also accepted with --all-features and --no-default-features |
| c8 `-Zfeature-unification` | REFUSED 101: "-Z flag is only accepted on the nightly channel" | `--config resolver.feature-unification=package` is ACCEPTED on stable 1.100.0 |
| c9 | `type -a cargo`: mise command-wrappers cargo, then ~/.cargo/bin/cargo; cargo-nextest and mbx on PATH | `<tmp>/mbx` populated (1284 entries) when MBX_CACHE_DIR points there |
| c10 old `velnor-ci lane-guard --features x --filter test(a_x_only)` inside nextest | exit 0 (1.7s to 2.8s) | with CARGO_BIN_EXE and NEXTEST_BIN_EXE paths (same path in a plain run). `leave_cargo_run` (#2993) is NOT in this origin/main |
| weak `dep?/f` (`wk`, `wk,lib-b`, `strong`, `leaf/wk`) | all ACCEPTED | listings identical (lib-b is not listed in either); the `cargo tree` check that lib-b stays off under the weak form was NOT run, so item 8's weak-dep semantics are unresolved |
| default-features=false closure member (lib-d) | `-p leaf` and `-p leaf --no-default-features` do not list d_dflt_only; `--workspace` lists it (lib-d gets its own defaults as a member); `--workspace --no-default-features` does not | narrowed list differs from workspace list here: design's equality check must produce Inexpressible for plain mode |

## Archive runs and stale binary: NOT DONE
`cargo nextest archive -p velnor-ci` works (38 files, 48 MB, about 0.5 s after the build). The archive runs under default and ci
FAILED in my test code (spawn returned ENOENT inside the probes, after about 17 to 27 s; cause unknown, extracted binary exists
at <extract>/target/debug/velnor-ci). The test was changed afterwards so a failed spawn is recorded (SPAWN-ERROR) instead of
panicking; the re-run (step3: re-archive, default, ci, stale-binary with the original binary renamed away) never got the lock.
Unanswered: does the test find the extracted remapped binary; archive probe results.

## Pollution
`find ~/.cache/mbx -newer mark`: 0 after the archive runs, the plain run and the full-suite run. (The real mbx store on this
mac is ~/Library/Caches/mbx; it grows from the outer builds themselves, 111 to 58064 entries, so it is not a usable signal. The test child's
MBX_CACHE_DIR=<tmp>/mbx keeps the children out of it.) Count: 0 for `~/.cache/mbx`.

## Timings
- Cold fixture list: about 0.3 to 3 s per list. P2-sized workload (7 narrowed + 2 workspace lists, own fixture each) under the
  full-suite ci run (18 threads, machine load average about 180 from other builders): plain 33.3 s (worst single list 8.8 s, a
  `--workspace --features x` list), all 28.2 s, no_default 16.3 s (several lists refused quickly, see tsv).
- Full velnor-ci suite from the archive under `--profile ci`: 2903 tests, 2858 passed, 45 TIMED OUT in 848 s. Most are existing tests at the 2 s
  fallback under this load; spike `probes_c1_to_c10` timed out at its 60 s. This run is not clean evidence (load average about 180).
- Probes alone, plain run: about 15 to 20 s.

## Recommended nextest.toml override (provisional)
`lane_scope_compile::`: P2 worst case 33 s under extreme load, about 6 to 10 s unloaded, so a 30 s period with terminate-after 2 (60 s)
is ample for one mode; because the three modes ran in separate tests, keep one `terminate-after = 2` and add `threads-required = 2`
only if repeated runs under full parallel load still time out. Not verified against a clean run.

## Invalidations / design notes
- Nothing refuses a feature the design assumed accepted, except c3, which the revised design already expects (P1b kept).
- c6 detail for the design: use the rename key in the qualified feature.
- Plain-mode `-p leaf` vs `--workspace` differ for default-features=false members: expect Inexpressible.

## Next step
Rebuild the archive (the test changed) and rerun, through heavy.sh in one batch: archive; default and ci archive runs of
`lane_scope_spike::probes`; stale-binary run (rename the original target/debug/velnor-ci away, restore it after); then
cargo tree for weak `dep?/f`. Then mbx clean, `git worktree remove`, `git worktree prune`; delete scratch folder
/Users/donbeave/Projects/tailrocks/velnor-a2u0-scratch-18973. Nothing here is meant to be kept or merged.
