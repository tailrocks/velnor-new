# Rules

Shared working agreement: keep this section byte-identical across projects. Project-specific rules live under `## This project` below.

- No legacy code. Finish every migration: remove old paths completely — no compatibility shims, aliases, or deprecation periods. Breaking changes are preferred.
- Research project: unsafe, breaking changes expected, never production-ready. Break things when needed; deliver fast.
- Verification gates: verify from the repo root before committing or merging. Run tests with cargo nextest, never cargo test.
- Tests are not forbidden. You must write tests wherever you add or change required behavior.
- Never write a test without a reviewed plan first: an independent subagent must confirm what behavior it proves, which real positive and negative scenarios it covers, and why existing tests cannot cover it.
- Prefer fewer high-signal tests over many low-signal tests. Never write a test for coverage numbers or KPIs, and never judge a suite by count or coverage %.
- Test integration-first through public APIs asserting resulting state, not interaction sequences; test internals only for pure logic unreachable observably; forbid mirror-logic assertions and unreviewed snapshots.
- Never mock owned code. Doubles and fakes are permitted only at unowned external I/O (network, clock, filesystem, OS) behind interfaces you own; if a small change breaks many doubles, consolidate toward real coverage.
- A red test must name broken user-observable behavior, never a reshaped abstraction or bad double; a red from reshaping or a bad double means fix the test, and analyze an expected behavior change before updating its tests.
- When an issue escapes, do not just append a test; analyze why current tests missed it and rethink coverage conceptually (seek independent review for significant escapes) before writing or refactoring the test.
- Keep a test only if observed red on broken code and green on fixed code, verified by an independent subagent. Keep tests hermetic and deterministic (seeded randomness, fake clocks, no live network); quarantine flakes at once; never skip, weaken, edit, or delete a test to hide broken required behavior.
- Run narrow tests per change and the full relevant suite before done; keep the loop fast enough to run every time.
- No comments in code. Code is the source of truth; a comment creates ambiguity about what is right, code or comment. Keep a comment only when functionality requires it: SPDX license headers for REUSE compliance, clap `#[command]`/`#[arg]` help text and similar string literals consumed by tools, parser directives such as Dockerfile `# syntax=`, and machine-generated files that the repo's own generators verify byte-identical. Never keep explanatory, TODO, or SAFETY comments; when code seems to need explanation, rewrite the code instead.
- Judge correctness, consistency, and project fit. Never defer a known-wrong state for ROI, cost, effort, or edge cases.
- Stop only when the required change is proven impossible with the available tools or model. When uncertain, inspect, test, and measure first.
- Before fixing a bug, identify why the architecture permitted it and whether the same structure permits related bugs. Prefer fixes that remove the enabling condition; use a symptom-layer patch only when the root fix is proven infeasible or belongs in a separate change, and name the deferred root cause.
- Delegate first: use subagents for parallel research, implementation, review, and independent verification. Resolve ambiguity autonomously from evidence and project docs.
- Commit verified changes frequently; push regularly. Prefer one branch; add another only for safe isolation.
- Before every PR merge, read all reviews, comments, replies, and unresolved or outdated threads. Use independent subagents to verify findings against code, tests, docs, and recorded decisions.
- For accepted feedback: fix, verify, commit, push, and reply with the fixing commit URL before resolving. For rejected feedback: reply with evidence and rationale before resolving. Re-fetch feedback at the final head SHA. Merge only with zero unaddressed feedback and all required checks and approvals satisfied. Only explicit, PR-specific human authorization permits ignoring identified feedback.
- Keep instructions lean; explanations, plans, and progress belong in documentation, not here.

## This project (velnor-new)

- Read [`docs/goals.md`](docs/goals.md) first. It names the rule book for each part of the code, and it is the rule book for new work (`crates/velnor-gen`, `crates/velnor-model`, `crates/velnor-release`, `crates/velnor-render`, `crates/velnor-rust`, `crates/velnor-ci`, `crates/velnor-local`, `crates/velnor-cache-rules`, `crates/velnor-runner-*`, `crates/velnor-resource-probe`): vision, promises, targets and design rules.
- Roadmap work (the issues under #574): follow [`docs/roadmap.md`](docs/roadmap.md). It says where to start, how one issue is done and when to ask the owner.
- The old engine (`velnor-actions`) is deleted (#1459): `velnor-gen` writes every generated workflow. What is left of the old code (`crates/velnor-archive-guard`, `.velnor/`, the qualification scripts under `qualification/` and `scripts/`) is maintained, not developed. Read [`docs/hard-decisions.md`](docs/hard-decisions.md) before you change it.
- Never silently change `docs/goals.md` or a hard decision; changing one requires the human owner's explicit approval.
- Sources of truth for GitHub Actions: [actions/runner](https://github.com/actions/runner), [actions/scaleset](https://github.com/actions/scaleset), [actions/runner-images](https://github.com/actions/runner-images). Check the original source for compatibility and record it in [`docs/proposed/github-actions-reference.md`](docs/proposed/github-actions-reference.md). Never guess protocol contracts or operational semantics.
- GitHub Actions workflows run on `ubuntu-26.04` or `ubuntu-26.04-arm`, never `ubuntu-24.04`; `velnor-gen` refuses older Ubuntu labels.
- Quality: enforced by CI and compiler gates; see `docs/proposed/ci-maintenance/rust-quality-contract.md`.
- Verification gates: the full local gate is the `run:` steps of the generated `.github/workflows/ci.yml` jobs and of `.github/workflows/repository-checks.yml` that the changed paths select, read from the workflow files. The quick reference and the procedures are in [`docs/implemented/ci-maintenance/repo-verification.md`](docs/implemented/ci-maintenance/repo-verification.md#the-verification-suite).
- Every Rust command goes through mise and mbx: build, check, clippy, `cargo nextest` and `cargo run`. `cargo doc` is allowed without mbx (exception 3). In a fresh checkout or worktree run `export MISE_TRUSTED_CONFIG_PATHS=$PWD; mise install`, then check that `type -a cargo | head -1` shows a path under `mise/command-wrappers/bin/` and that `mbx doctor` passes. Never set `CARGO_TARGET_DIR` or call a toolchain's cargo directly; parallel worktrees share compiled work only through mbx. After a slow build, run `mbx analyze` and fix the cause. The allowed exceptions are in [`docs/implemented/ci-maintenance/repo-verification.md`](docs/implemented/ci-maintenance/repo-verification.md#everything-goes-through-mbx).
- Read these only when you change the old code that is left:
  - Requirements and adopted contracts: read `docs/reviews/pr-1.md`, `docs/reviews/pr-1-adoption.md`, and `docs/reviews/pr-1-disposition.md`. Specifications live in `docs/proposed/*` (OpenTofu: `docs/proposed/opentofu-contract.md`); procedures live in `docs/implemented/*`. Pins and exceptions: `.velnor/version-policy.toml`.
  - Cache: read `docs/proposed/cache-decisions.md` and `docs/proposed/cache-contract.md` before touching cache keys, families, saves, or pruning.

### Speed initiative

- The initiative [#2876](https://github.com/tailrocks/velnor-new/issues/2876) in the project Velnor is the current priority: the lowest PR-to-main time, dogfooded on `velnor-runner` on the owner's Mac. Its tasks take precedence over the roadmap under #574 and over `docs/research/velnor-runner-2026-11/delivery-plan.md`.
- For the tasks of this initiative, work fully autonomously. Never ask the owner and never wait for them; decide from evidence, and this overrides the roadmap rule on when to ask. For a hard design decision, consult a subagent on Opus 5.5 at high effort, then decide and record the decision on the issue. Owner tasks of this initiative are done by the agent.
- Models: never Fable. Haiku 5.5 for mechanical work, Sonnet 5.5 for building, Opus 5.5 only for reviews and hard decisions. Effort is low or medium by default, high for reviews and the runner protocol, never xhigh or max. Follow each task's routing fields. For this initiative these model and effort rules override user-level agent policy.
- Do not commit `mise.lock` changes that `mise install` makes in a fresh worktree ([#2918](https://github.com/tailrocks/velnor-new/issues/2918)). Restore the file with `git checkout -- mise.lock` before you commit.
- Run with heavy parallelism: one git worktree per task, builders and reviewers in parallel.
- Build and verify locally on the Mac before every push: the task's Done when commands and the full gate. CI confirms a result; it never discovers one.
- Use stacked pull requests. Start a task as soon as its blockers have open pull requests: branch from the blocker's branch and run `gh pr create --base <blocker branch>`; after the blocker squash-merges, run `git fetch origin main`, then `git rebase --onto origin/main <old base sha>`, where `<old base sha>` is the blocker head commit the branch was built on, then `git push --force-with-lease` and `gh pr edit <number> --base main`. If the rebase conflicts in a file that velnor-gen generates (.velnor/rust-metadata.json, .github/workflows/*.yml), do not merge it by hand: during the rebase, take either side of each conflicted generated file with `git checkout --theirs <file>`, run `cargo run --locked --package velnor-gen --bin velnor-gen -- --root . generate`, stage every path it changes, then run `git rebase --continue`. Use `--force-with-lease` for this on stacked task branches of this initiative. Never wait idle.
- `velnor-runner` takes only the best of tailrocks/velnor-legacy. Never copy outdated, deprecated or compatibility-only code; port from actions/runner only what GitHub's service requires today. Performance comes before compatibility.
- File every friction with taskrock or Velnor as a Bug with status Triage in the project Velnor, then continue.

### Review guidelines

- Review a change to new work with the section "How to review a change" of [`docs/goals.md`](docs/goals.md).
- Authors and reviewers, including Codex, must read and enforce [CI performance review](docs/reviews/ci-performance.md) and [required developer evidence](docs/reviews/ci-performance-evidence.md) on every PR that changes anything `docs/goals.md` assigns to the existing engine. Enforce the target, not today's baseline: improve touched behavior, fix its inherited violations in the same PR, and reject regressions or missing proof. An issue or follow-up promise never substitutes for a required fix.
- Keep repository documentation evergreen: describe current contracts and procedures, without verification-date logs or specific PR/branch references. Keep change-specific evidence in PR descriptions, review discussions or issues; use git history for chronology.
