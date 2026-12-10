# Affected selection: pull requests test only what they affect

Note: crate paths below that name `crates/velnor-actions-*` and the `plan-v1`/`merge-v1` operations describe the retired engine (deleted in #1459). `velnor-ci` implements the selection now; the policy is unchanged.

Former hard decision 3 (pull requests test only what they affect) was removed with the engine's Rust path in #608.

A pull request runs only the crate jobs its change can affect. The other crate
jobs are skipped as whole jobs: no runner, checkout, tool setup, cache restore,
or build. `Required` proves every skip against the plan. Pushes to the default
branch, merge groups, and dispatched qualification runs still run every job.

Example (two libraries and eight apps): touching library `util`, used only by
app `a2`, runs `Rust / util` and `Rust / a2`; the other eight crate jobs are
skipped. Touching only app `a1` runs only `Rust / a1`.

## Event policy

| Event | Mode | Why |
|---|---|---|
| `pull_request` (same-repository and fork) | affected | Owner requirement. |
| local pre-push plan | affected | Developer preview over the working tree against `HEAD` only; unpushed commits are not in its change set. |
| `push` | full | The default branch is the backstop and refreshes protected caches. |
| `merge_group` | full | The last gate before the default branch. |
| `workflow_dispatch` (qualification) | full | Qualification measures complete runs. |

`selects_affected_work` in
`crates/velnor-actions-contract/src/workflow/plan_jobs.rs` is the single event
policy, an exhaustive match: a new event must choose a mode there. The planner
(`selection_mode`) uses it, `Plan::validate` rejects any `not_affected` job or
obligation on a full-run event, and `Required` rejects the same against the
merge-time actual event (`not_affected_on_full_event`), so a planner bug cannot
skip work on `push`, `merge_group`, or `workflow_dispatch`. Full runs record
`full_run_event:<event>:all_changed`.

The first attempt of a push to one branch shares one concurrency group per
workflow (the ref), and the `Image` workflow does the same; a re-run of a push
keeps a group of its own, so a newer push never drops a requested re-run.
GitHub runs one run of a group at a time, keeps one pending, and drops an older
pending push when a newer one arrives; nothing is cancelled in progress unless
`[ci] cancel_superseded_push` is set, which also cancels the run in progress for
a first attempt on the default branch and is refused unless the newest run covers
what a cancelled run would have judged (`on_main = "everything"`; a merge queue
does not cover a direct push that bypasses it). With `on_main = "affected"` a push run selects
by the commits of its own push, so the newest run does not cover a dropped
pending push; that is the cost of the default and what the key refuses. A dropped commit
has no green `Required` and no `sha-<commit>` image of its own: re-running its Image push run publishes that image, which a release
tag on that commit needs. The release workflow ignores a cancelled CI run and
releases only the tip of the default branch. In CI, `merge_group`, `schedule`
and `workflow_dispatch` runs keep their own run id as the group.

The generated `pull_request` trigger includes `edited`. Retargeting a pull
request's base branch re-runs the plan, so a narrow green `Required` computed
against the old base never certifies a diff it never saw.

## Change set

The plan compares `base...head` (three-dot, merge-base) with `--no-renames`, so
both sides of a move are listed. The plan checkout is the pull request merge
ref, so the head graph already describes the merged tree. That holds only when
the merge commit's first parent is the pull request's `base.sha`: after a
retarget or a base push, `refs/pull/N/merge` can lag, and the graph would
describe a tree the change set never saw. Any of these selects everything and
records a stable `*:all_changed` or `*:selecting_all` warning:

- a merge checkout (`HEAD != head`) whose `HEAD^1` is not `base`
  (`comparison_unavailable:stale_merge_ref:all_changed`);
- a missing or invalid base, a Git failure, non-UTF-8 index names, untracked
  files, or a modified tracked file in the checkout (`dirty_worktree`): the tree
  under test must be the committed head;
- any `Cargo.lock` change (`cargo_lock_changed:all_changed`); a lock-entry diff
  is deferred to phase 1b;
- the root `Cargo.toml` or root `.cargo/config*` (`root_config_changed`);
- `.velnor/**`, `.github/**`, or a path outside the repository;
- a workspace with no complete resolved graph
  (`comparison_unavailable:resolve_graph:<root>:<reason>:all_changed`);
- a tracked symlink owned by a package that escapes the repository, dangles, or
  loops (`symlink_unbounded:<path>:<reason>:all_changed`);
- any changed path no rule below claims (`unclassified_files:all_changed`);
- a Git older than 2.42 when the plan must read base manifests
  (`git_too_old:all_changed`): the planner reads them with NUL-framed
  `git cat-file -Z --batch`, so paths that contain a line feed are read
  exactly. Git 2.42 is the minimum for that read. A change that needs no base
  manifest, such as one that only touches configured non-inputs, stays precise
  on an older Git.

A change to a **declared tool version** selects everything
(`project_tool_config_changed:all_changed`): generated CI runs the versions
the project declares (hard decision 4). Every location Mise reads `[tools]`
from counts (`mise.toml`, `.mise.toml`, `mise.<env>.toml`, `mise.local.toml`,
`.config/mise.toml`, `.config/mise/config.toml`, `.config/mise/conf.d/*.toml`,
`mise/config.toml`, `.mise/config.toml`, `.tool-versions`, `rust-toolchain.toml`,
`rust-toolchain`). The base and head files are parsed with the generator's
reader (`project_tool_sources.rs`) and only the declared catalog versions are
compared, so editing a task, a Node pin, or a comment selects nothing on its
own; such a file is reported like an advisory tool file
(`toolfiles_only:all_unchanged` when nothing else changed). `mise.lock` and
`.mise.lock` always select everything, as does any doubt (a file that does not
parse, or a side git cannot show). Nested Mise tool files stay advisory and
never select work.

## Ownership

`crates/velnor-actions-orchestrator/src/select_affected.rs` claims each changed
path for every package that can read it. Rust claims and the unowned check run
over the full change set. OpenTofu root selection sees only the paths a Tofu
node owns (`select_tofu.rs`), as its own independent claim: a path inside a
crate directory that a Tofu root also owns selects the crate, and a path a Tofu
root owns but no Rust rule claims is unowned for Rust and runs every Rust job
(a repository-root Tofu project therefore never hides Rust changes). Claims are
a union:

1. **Package directory.** The deepest package directory containing the path.
   Packages are workspace members plus every in-repository path package in the
   full resolve, so a vendored or `[patch]`ed crate owns its own directory.
2. **Scoped Cargo tool configs.** `clippy.toml`, `.clippy.toml`,
   `rustfmt.toml`, `.rustfmt.toml`, and `.cargo/config` / `.cargo/config.toml`
   at directory `D` claim every member at or below `D`, because those tools
   search upward from each member.
3. **Workspace roots.** A workspace's root `Cargo.toml` or
   `.config/nextest.toml` claims every member of that workspace.
4. **Declared inputs.** Every `[[stacks.rust.inputs]]` rule whose glob matches
   the path claims its named packages. A file inside package X's directory that
   is declared as an input of package Y selects both X and Y.
5. **Tracked symlinks.** Each tracked symlink (`git ls-files -s`, mode
   `120000`) is resolved component by component with full symlink semantics
   (chained and directory links). The packages that own the link (rules 1-4)
   claim the resolved target and every link hop on the way.

The root package (manifest at the repository root) owns every path by prefix.
It is selected for paths it owns, but it never counts as a claim for the
unowned check: a stray file under a root package still selects everything.

Java, frontend, documentation, and other non-Rust paths are unowned, so a pull
request that changes them runs every Rust crate job, unless the project lists
them in `non_inputs` (next section).

### Non-inputs

`[stacks.rust] non_inputs` is a list of globs, empty by default, in
`.velnor/config.toml`.

```toml
[stacks.rust]
non_inputs = ["docs/**"]
```

Each glob is `<seg>(/<seg>)*/**`. A segment is `*` or one or more of
`A-Za-z0-9._-` that are not all dots. Anything else fails with
`bad_glob:<glob>`: `?`, `[`, `{`, partial wildcards such as `do*`, `**` before
the tail, `.`, `..` and empty segments, a bare directory (`docs`, `docs/`) and
root files (`Cargo.lock`, `mise.toml`). A repeated glob fails with
`duplicate_glob:<glob>`. A path matches when a strict ancestor directory
matches the prefix before `/**`; one `*` is exactly one directory level. So
`docs/**` matches `docs/a.md` and `docs/sub/b.md`, and `docs/*/**` matches
`docs/sub/b.md` but not `docs/guide.md`. The planner, config validation, the
claim checks, the sparse exclusion and the guard all use this rule; the
`non_inputs_differential` test compares the planner with real `git`
sparse-checkout and `:(glob)` pathspecs over generated globs.

A path that matches is removed from the Rust change set (Rust claims, the
unowned check and forced packages see only the remaining paths). Bun, image,
OpenTofu and `evidence.paths` still see it, so a docs-only change plans no Rust
job and the other stacks decide for themselves. A path outside `non_inputs`
keeps "unowned runs every Rust job".

Config load rejects a glob that overlaps something the planner treats as an
input. The error is `non_input_overlaps_claim:<kind>:<glob>` with `<kind>` one
of:

| Kind | Overlap |
|---|---|
| `github` | a path under `.github/` |
| `velnor` | a path under `.velnor/` |
| `package_dir` | a package directory |
| `declared_input` | a `[[stacks.rust.inputs]]` glob or a `[[checks]].inputs` glob |
| `read_target` | a path a scanned read targets |
| `symlink` | a tracked symlink, its hops or its target |
| `lockfile` | a Cargo lockfile |
| `tool_file` | a known tool file (for example Mise or toolchain configuration) |

Config load also rejects `non_inputs` that the exclusion cannot make safe, with
`non_inputs_unsupported:<reason>`:

| Reason | Meaning |
|---|---|
| `unbounded_read:<package>` | the package has a read the scan cannot bound (for example a `CARGO_MANIFEST_DIR` path with `..`) and no `[[stacks.rust.inputs]]` rule with `complete = true` |
| `outside_read:<package>` | the package reads a path outside the repository (for example an absolute `include_str!`) and has no complete rule |
| `non_rust_check:<check id>` | a named check has no input under a package directory or a declared Rust rule, so its checkout is not a Rust checkout |
| `case_conflation:<path>` | a tracked path is classified differently with and without ASCII case folding, which a case-insensitive checkout would do |
| `root_package` | a package manifest sits at the repository root, so no path can be excluded |

A failed repository scan fails with `non_input_scan_failed:<problem>`.

The exclusion is enforced in the checkout, not only in the plan. Every job that
builds, tests, lints or ships Rust (crate, named check, suite, seed, ledger CLI,
`cargo-deny` and `cargo-machete` jobs) checks out with a non-cone sparse
exclusion (`sparse-checkout-cone-mode: false`, patterns `/*` then `!/<glob>`)
on every event, including `push`, `merge_group` and `workflow_dispatch`. A step
named `Verify non-input paths are absent` runs right after the checkout and
fails with `non_input_present:<path>` when a tracked non-input path exists on
disk. The guard lists the tracked paths into a file first, so a Git failure
aborts the step instead of passing it. The plan, actionlint, `Required` and
non-Rust jobs keep the full tree. An ignore list without this absence
enforcement stays forbidden.

### Declaring inputs

A package that reads files outside its own directory declares them in
`.velnor/config.toml`. Unknown package names fail configuration loading. Until
it does, the read scan below forces the package on every pull request.

```toml
[[stacks.rust.inputs]]
globs = ["backend/eth-model/src/main/proto/**", "backend/tailrocks-type/src/main/proto/**"]
packages = ["example-repo-14"]

[[stacks.rust.inputs]]
globs = ["scripts/lightdash-migration/evidence/**"]
packages = ["lightdash-csv-delivery-app"]
```

Globs support `**`, `*`, `?`, `[...]`, and `{a,b}`. Packages are exact Cargo
package names. `complete = true` on a rule states that the named packages'
rules list all their out-of-directory inputs (see the read scan below).
`walks` on a rule lists the base directories (`.` for the repository root) whose
tree the named packages' tests or build script walk; see the walk reads below.

velnor-new declares the packages whose tests read the repository with
`complete = true` rules. `velnor-ci`, `velnor-gen` and `velnor-local` walk the
whole repository and declare no walk, so they stay forced. `complete = true` covers a package's unbounded reads
and its build script. It never covers a read of a literal path or directory:
that read is covered only when a glob of a rule naming the package claims it,
so each such path is listed in a rule of the package that reads it. A package
without `complete = true` stays forced while it has a build script or a read
that no rule of the package covers.

### Read scan (fail-safe)

`src/select_reads.rs` and `src/select_reads_scan.rs` scan every tracked `.rs`
file and attribute it to its deepest package. Detected reads:

| Form | Target |
|---|---|
| `include_str!`, `include_bytes!`, `include!` of a literal | resolved from the file's directory |
| `concat!(env!("CARGO_MANIFEST_DIR"), "...")`, anywhere | resolved from the package directory |
| `#[path = "..."]` | resolved from the file's directory; the target is scanned as part of the package |
| `read`, `read_to_string`, `read_dir`, `open`, `metadata`, `symlink_metadata`, `canonicalize`, `copy` with a literal starting `..` | resolved from the package directory (Cargo's test and build-script cwd) |
| a string literal starting `..` that names a tracked file or directory outside the package | resolved from the package directory |
| a string literal starting `..` that resolves to an ancestor of the package (the repository root, `crates`), in a file that mentions `CARGO_MANIFEST_DIR` or `current_dir` | a walk of that ancestor, and every other literal of the file that names a tracked path under it (below the root only a literal containing `/` or `.`) is a read |
| two `parent()` calls within a dozen tokens (for example `.parent().and_then(Path::parent)`), or any `ancestors()` call, in such a file | a walk of the ancestor that many steps up (`ancestors()`: the root) |
| `CARGO_MANIFEST_DIR` or `current_dir` plus a literal with a `..` component, or `parent()`/`ancestors()`, in one file | unbounded (`manifest_dir_escape`); a literal that is only compared (`== ".."`, `".." =>`) is not a read |
| an include whose argument is not a literal or manifest-dir `concat!` | unbounded (`include_argument`) |

`include!` and `#[path]` targets are compiled into the package: each tracked
target (any owner, any extension) is scanned in turn, with `CARGO_MANIFEST_DIR`
resolved against the including package, and the anchor and escape signals of
all of a package's files combine. `env!("OUT_DIR")` includes read build output
and are ignored. A resolved read is covered when the package claims the target
(rules 1-5 above), or when no package claims it and nothing claimable lies
below it (a change to an unowned file runs everything already; a directory
such as the repository root reaches every package beneath it). A
read outside the repository can never change with a pull request and is
ignored. An unbounded read is covered only once a `[[stacks.rust.inputs]]`
rule naming the package sets `complete = true`: the owner's statement that the
package's rules, together, list every path it reads outside its directory. A
rule without `complete` adds claims but never silences an unbounded read. A walk of
an ancestor is a read of every file beneath it, which no rule can bound by trust:
it is covered only when a rule naming the package claims the whole ancestor (for
example `crates/**` for `crates`) or lists the base in `walks = ["."]`, the
owner's statement that the package walks that base and that the rule's globs list
exactly what it reads there. A package that walks the repository without either
stays forced. Every uncovered package records
`undeclared_reads:<package>:<file>:<reason>` and counts as changed.

Limits, by construction of a static scan: a read through a computed path with
none of these anchors, an environment variable other than `CARGO_MANIFEST_DIR`,
a spawned process (`git rev-parse --show-toplevel`, a script), a non-Rust file,
a macro that expands to a read, or a single `parent()` step from the manifest
directory is invisible, and a declared input is not verified. These are the residual false negatives that phase 1b's in-job read
verification closes; `push` and `merge_group` full runs remain the backstop.

## Dependency graph

`qualify_workspaces` (`src/inventory_resolve.rs`) already runs
`cargo metadata --format-version 1 --locked --offline --all-features` for every
lockful workspace after the plan job fetches Cargo sources. Selection parses
that document (`velnor_actions_rust::parse_resolved_graph`) for every resolved
dependency edge of every kind and target, plus every in-repository path
package. Registry crates therefore connect apps to `[patch]`ed and vendored
crates (`app -> lapin -> amq-protocol -> amq-protocol-types`). A qualification
failure fails the plan; an unparsable resolve fails closed to everything.

A lockless workspace has no resolve. If none of its packages declares a
registry or git dependency, its path edges are the complete graph; otherwise it
fails closed.

The affected set is the reverse closure of the claimed packages over the union
of the resolved edges and the base and head path-dependency edges (so an edge
removed by the pull request still selects its old consumer).

## Plan dispositions

Each obligation is `execute`, `reused_from_task_cache` (fails closed in
`Required` until restore proofs exist), or `not_affected`. On an affected-mode
event, an unchanged Rust obligation is `not_affected`. Fail-safe signals are
applied before the reverse closure, so they reach dependents. Forcing depends
on the change set:

| Change set | Forced packages |
|---|---|
| empty diff (`no_affected_files:all_unchanged`) | none |
| only paths in `non_inputs` | none |
| only tool files (`toolfiles_only:all_unchanged`) | run, with their dependents |
| `non_inputs` paths plus a tool-file edit | run, with their dependents |
| a Rust-visible path | run, with their dependents |

- `undeclared_reads` (build script, or an uncovered source read): the package
  joins the claimed set whenever forcing applies, and its dependents run with
  it;
- `archive_source_unbound`: an unchanged sharded Nextest archive whose source
  identity is not content-bound fails the plan rather than executing alone
  (unreachable today: the closure digest always binds the source).

Each crate job then gets one disposition in `plan.jobs`:

- `not_affected` when every obligation it owns is `not_affected` and it is a
  Rust crate job; OpenTofu root jobs and named check jobs always `run` in phase
  1;
- otherwise `run`, and any `not_affected` obligation it owns executes with
  reason `job_runs`;
- a job another running job needs (a cross-job gate) also runs, with reason
  `needed_by_running_job`, so an implicit `needs` skip never hides it.

`Plan::validate` enforces the pairing: a `not_affected` job owns only
`not_affected` obligations and no matrix entry; a `run` job owns at least one
matrix entry; every obligation names a planned job.

## Generated workflow

- The plan job exports `not_affected_jobs` (`,rust-a,rust-b,`, sorted, or empty)
  and `plan_attempt` (`github.run_attempt` of the attempt that ran the plan).
- Each Rust crate job carries
  `if: "!contains(needs.plan.outputs.not_affected_jobs, ',<job-id>,')"`. The
  list is negative: an empty or missing output runs everything, and the
  implicit `success()` skips every crate job when the plan fails.
- Every job downstream of the plan binds run-scoped identities (plan artifact,
  run directory, crate artifact names, report run keys) to
  `VELNOR_RUN_KEY_ATTEMPT`, set from `needs.plan.outputs.plan_attempt`. A "re-run
  failed jobs" attempt therefore finds the plan its first attempt produced, and
  crate report uploads use `overwrite: true` so a re-run replaces the failed
  attempt's report.

## Required verdict

The protected check `Required` is the `required-gate` job. It needs only the
verdict job `required` (`Required verdict`), runs under `always()`, and its one
step fails unless `needs.required.result == 'success'`. The verdict keeps
`if: ${{ !cancelled() }}` so a cancelled run never spends minutes judging
reports while holding the concurrency group (the hang #187 fixed). Without the
gate, a cancelled run left the verdict skipped, and GitHub reports a skipped
required check as successful: a PR whose only run was cancelled (by hand, or
superseded) satisfied protection. The gate fails within one runner start
instead; with `cancel-in-progress`, a superseding run in the same concurrency
group starts only after that and reports its own gate later.

The required verdict compares each crate job's plan disposition with its observed result
(`needs.<job>.result`):

| Plan | Observed job | Verdict |
|---|---|---|
| `run` | success + valid reports for every obligation | pass |
| `run` | skipped | fail (`planned_job_skipped`) |
| `run` | failure / cancelled / missing | fail / cancelled |
| `not_affected` | skipped | pass; no report expected |
| `not_affected` | success | fail (`gate_mismatch`): the generated gate disagreed with the plan |
| `not_affected` | failure / cancelled | fail / cancelled |
| plan missing, invalid, or failed | any | fail (`planning_failed`) |
| any `not_affected` work on a full-run event | any | fail (`not_affected_on_full_event`) |

Jobs the plan does not list (plan,
actionlint, named checks, OpenTofu roots) keep the existing rule: skipped is
never success. `fetch-reports-v1` downloads
only the artifacts of matrix entries, which exist only for `run` jobs.

## Phase 1b (deferred, tracked here)

- **In-job read verification.** Each running crate job collects rustc dep-info
  and build-script `rerun-if-changed` paths per member unit and fails
  `Required` with `undeclared_input:<package>:<path>` for any read outside its
  own directory, its path dependencies, and its declared inputs. Until it
  ships, packages with a build script or an uncovered scanned read always run
  (`undeclared_reads`), and the scan's limits above are residual risk.
- **Runtime-read capture** on test and doctest steps, required before any
  `ignore` list may exist.
- **`ignore` list** for paths asserted irrelevant to every Rust task.
- **Lock-entry diff** instead of running everything on any `Cargo.lock` change.

## Tests

The selection is implemented by `velnor-ci` (`crates/velnor-ci/src/plan_request/diff*`, reading the `stacks.rust` rules of `.velnor/config.toml`) and tested in `crates/velnor-ci/tests/it/` (the `plan_diff` recordings under `tests/it/data/plan_diff/`: one case per event, with the changed files, the plan request and the expected `not_affected` jobs). The old `velnor-actions` engine, its `plan-v1`/`merge-v1` operations and their tests were deleted in #1459; the policy above is unchanged.
