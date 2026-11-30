## Outcome

The preregistered experiment (`docs/research/tap-pr-update/plan.md`, merged by `t20plan`) has been run against `tailrocks/velnor-lab` with the workflows of `t20setup`. Its raw data and its verdict are archived under `docs/research/tap-pr-update/` (`raw/`, `result.md`). This task publishes them in a velnor-new pull request together with a checker, `docs/research/tap-pr-update/verify.ts`, merged whatever the verdict is (owner resolution R25).

The verdict is known and final for this trial: `Verdict: FAIL` at measurement 2. The first preregistered dispatch (`automerge=yes`) was rejected with HTTP 422 because the lab workflow's choice list does not accept `yes` (the lab workflow is fixed by a separate task, not here). Measurements 3 to 7 are `not_run`. The lab is back to the state it had before the run, except for the three workflow files that `t20` removes. The FAIL keeps `t20` blocked on a PASS from a later trial.

This task proves only what the committed FAIL archive supports. The checker accepts that archive and rejects the listed mutations of it. It does not verify a PASS: it fails closed on one. A verifier for a PASS verdict is a separate task that waits for a real PASS trial.

## Decisions already made

- **Source.** Start from the signed revision `df6bc94645a66bbb63074cde693e4ffa2cd60a99` of branch `feat/issue-3177-parked-1796002826` (pull request https://github.com/tailrocks/velnor-new/pull/3361, closed unmerged). Bring `docs/research/tap-pr-update/raw/`, `result.md`, `verify.ts` and `verify.test.ts` from it with `git checkout df6bc94645a66bbb63074cde693e4ffa2cd60a99 -- <paths>`. `raw/` and `result.md` stay byte for byte as they are in that revision; `plan.md` is not touched. No lab write, no new trial and no rerun.
- **The plan is the specification.** The measurements, the evidence file names and statuses, the `ids.env` keys and the decision rule are the ones of `plan.md`. The HTTP 422 discrepancy is recorded in `result.md` already.
- **Scope of the checker: the FAIL path only.** Delete from `verify.ts` and `verify.test.ts` every success predicate of measurements 1 to 7 (chronology, run-attempt and workflow-revision binding, check-suite pairing, page totals, live corroboration of a PASS). Keep the rules below. Nothing in the pull requests https://github.com/tailrocks/velnor-new/pull/3321, https://github.com/tailrocks/velnor-new/pull/3328, https://github.com/tailrocks/velnor-new/pull/3349 and https://github.com/tailrocks/velnor-new/pull/3361 that concerns a PASS is built here; it belongs to the PASS-path verifier task.
- **Fail closed on PASS.** When `result.md` has `Verdict: PASS`, `verify.ts` prints exactly `PASS verification not implemented` to stderr, prints nothing to stdout and exits 1, before it reads anything else.
- **FAIL-path rules** (the checker always requires them; `verify.ts` checks the directory it sits in, so each test runs a copy of `verify.ts` as the user does, placed next to a temporary copy of `raw/` and `result.md`, with `gh` replaced by a read-only PATH shim and no network):
  - `result.md` has exactly one `Verdict:` line, `Verdict: PASS` or `Verdict: FAIL`.
  - Every measurement file that exists has `status` (`pass`, `fail` or `not_run`) and `observed`; `fail` and `not_run` also have `reason`. Every `not_run` names an earlier failed measurement. A `Verdict: FAIL` needs at least one `fail` status (or a failed cleanup predicate) and a named failed predicate in `result.md`; the checker asserts no success predicate.
  - `dispatch.json` captures the invocation. Its `observed.argv` is the preregistered one (`gh api --include --method POST repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches` with `ref=main`, `inputs[case]=fresh`, `inputs[payload]=one`, `inputs[automerge]=yes`, `return_run_details=true`), and `observed.http_status` 422 with a nonzero `observed.exit_code` supports a recorded `fail`. A successful or unrelated invocation, a missing status with exit 0, and a missing capture are rejected.
  - `ruleset.json` holds the creation response and readback. The ruleset ID is the same in `ruleset.json` (creation and readback), `cleanup.json` (`created.ruleset`) and `ids.env` (`RULESET_ID`).
  - Legacy name-level cleanup (owner decision https://github.com/tailrocks/velnor-new/issues/3352). The frozen capture is identified by the SHA-256 digests that `isFrozenCapture` of the parked revision already holds. For it only, name-level equality of `lab-before.json` and `lab-after.json` establishes the cleanup; no continuity of baseline ruleset IDs is claimed. Any other name-only capture is rejected. A new capture needs a complete pre-write name and ID inventory and an equal post-cleanup inventory.
  - `cleanup.json` and both lab projections exist and are equal; no experiment ruleset, recorded branch, recorded open pull request or non-terminal recorded probe run is left; pre-existing resources are untouched. The cleanup state is read live from GitHub on the real run.
  - `raw/ids.env` is data only, never sourced or evaluated: only the keys of the plan, no duplicate and no unknown key, positive decimal IDs, exactly 40 lower-case hexadecimal characters for the SHA keys.
  - No credential-looking string anywhere under `raw/`, and a diagnostic never prints the matched text.
  - On success it prints `evidence ok FAIL` and exits 0.
- **Routing.** The builder and reviewer routing of this issue is unchanged. The reviewer is the routed Codex gpt-6.2-sol at high effort.

## Steps

1. Bring the four paths of the source revision into the task branch (Decisions, Source). Commit signed off.
2. Edit `verify.ts`: remove the PASS success predicates, add the fail-closed PASS branch, keep the FAIL-path rules.
3. Replace `verify.test.ts` with the 19 named tests of Done when, each running the real entry point as above.
4. For each mutation test, record in the pull request body that it fails when its rule is removed from a scratch copy of the checker and passes with the rule in place.
5. Run the Done when commands. Open the pull request with `raw/`, `result.md`, `verify.ts` and `verify.test.ts`; its body ends with `Closes #3177`. Merge conditions for the manager: the pull request changes only paths under `docs/research/tap-pr-update/` and its body ends with that line.

## Done when

- [ ] `bun test docs/research/tap-pr-update/verify.test.ts` exits 0 and prints `19 pass` and `0 fail`. The 19 tests are named `A1` to `A8` below, with the letters as listed; no other test exists.
- [ ] `A1` (accepts the frozen FAIL archive): on an unmodified temporary copy, `verify.ts` exits 0 and prints `evidence ok FAIL`. The same holds on the committed tree against live GitHub: `bun docs/research/tap-pr-update/verify.ts` exits 0 and prints `evidence ok FAIL`.
- [ ] `A2a` to `A2d` (rejects dispatch capture mutations): a successful unrelated `argv`; HTTP 200 with exit 0; a missing status with exit 0; a missing `dispatch.json`. Each makes `verify.ts` exit non-zero.
- [ ] `A3a`, `A3b` (rejects ruleset mutations): a missing creation response in `ruleset.json`; a ruleset ID that differs between `ruleset.json`, `cleanup.json` and `ids.env`. Each exits non-zero.
- [ ] `A4a` to `A4c` (legacy name-level cleanup): the frozen capture is accepted by name only; a name-only capture with one changed byte is rejected; a new-style capture without a ruleset ID inventory is rejected.
- [ ] `A5a`, `A5b` (exactly one `Verdict:` line): zero lines and two lines each exit non-zero.
- [ ] `A6a` to `A6d` (`ids.env` is data only): a value with shell syntax is rejected and a marker file that the syntax would create does not exist; an unknown key; a duplicate key; a non-decimal ID or a SHA that is not 40 lower-case hexadecimal characters. Each exits non-zero.
- [ ] `A7a`, `A7b` (credentials in `raw/`): a GitHub token string in a raw file; a private-key header in a raw file. Each exits non-zero and its diagnostic does not contain the matched text.
- [ ] `A8` (fail closed): on a temporary copy with `Verdict: PASS`, `verify.ts` exits 1, prints nothing to stdout and prints exactly `PASS verification not implemented` to stderr.
- [ ] `grep -Ec '^Verdict: (PASS|FAIL)$' docs/research/tap-pr-update/result.md` prints `1`
- [ ] `git diff --quiet df6bc94645a66bbb63074cde693e4ffa2cd60a99 HEAD -- docs/research/tap-pr-update/raw docs/research/tap-pr-update/result.md` exits 0 (the archive is byte for byte the source revision)
- [ ] `D=docs/research/tap-pr-update/raw; diff <(jq -S . $D/lab-before.json) <(jq -S . $D/lab-after.json)` exits 0, and `jq -e '.ruleset_deleted == true and .branches_left == 0 and .runs_terminal == true and .preexisting_untouched == true' $D/cleanup.json` prints `true`
- [ ] `git diff --name-only origin/main...HEAD | grep -vc '^docs/research/tap-pr-update/'` prints `0`

Reviewer rule: the reviewer fails this task only for a listed case, or for a false accept or false reject on the committed fixtures. Any other finding is filed as a follow-up issue and does not block the merge.

## Out of scope

- Verifying a `Verdict: PASS` or any success predicate of measurements 1 to 7 (the PASS-path verifier task).
- Fixing the lab workflow input (the lab dispatch task), any lab write, any new trial.
- Changing the plan, `raw/` or `result.md`; installing the workflows (`t20setup`); removing them (`t20`).
- Building `velnor-ci homebrew propose` or `verify` (t23, t22v), the generated workflows (t24, t24f) and the tailrocks tap (t29, o29).

<!-- taskrock:homebrew-tap-m1:t20run -->

