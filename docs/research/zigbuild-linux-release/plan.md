# Linux-only zigbuild release trial

## Question

Does a release of `tailrocks/velnor-lab` with `platforms = ["linux-x64", "linux-arm64"]` and `target = "musl"`, built on `ubuntu-24.04` (x86_64) and `ubuntu-24.04-arm` (aarch64) with `cargo zigbuild` by the release workflow that the `velnor-gen` generator renders at `GEN_SHA`, publish two attested archives, `SHA256SUMS` and `COMMIT` from a tag push, with `Required` green on the exact lab commit?

The trial records wall time and runner minutes as description. It sets no time threshold.

This preregistration implements Goals rule 14 for the Linux zigbuild release path. The question, the measurements and the decision rule merge to `velnor-new` `main` before the lab changes or the tag push. t15qp prepares the lab configuration. t15q pushes the tag and runs the trial.

The Docker experiments of 2026-11-28 decided zigbuild. They built velnor-ci and velnor-gen for both macOS targets in 80 seconds with zig 0.17.1 and cargo-zigbuild 0.24.1 in `rust:1-bookworm` arm64. This trial is the live check that Goals rule 14 requires before the first tools release (t28) uses the path.

## Setup and state

### Where commands run

Set these variables before the first command. Every path in the commands below starts from one of them, so each command runs from any directory.

```sh
ROOT=$(git rev-parse --show-toplevel)
EVID="$ROOT/docs/research/zigbuild-linux-release/raw"
LAB=$(mktemp -d)/velnor-lab
D=$(mktemp -d)
mkdir -p "$EVID/api"
gh repo clone tailrocks/velnor-lab "$LAB" -- --filter=blob:none
```

- `$ROOT` is the `velnor-new` checkout that holds this plan.
- `$EVID` is the evidence directory, `docs/research/zigbuild-linux-release/raw/`. Every measurement file and every raw API response is saved there.
- `$LAB` is a fresh clone of `tailrocks/velnor-lab`, outside the repository. Every Git command on the lab uses `git -C "$LAB"`.
- `$D` is a new, empty download directory, outside the repository. It holds only the four release assets.
- After the evidence is saved, remove `$LAB` and `$D`.

Set the release and the lab pull request from the tag:

```sh
RELEASE_TAG=lab-zigbuild-linux-v0.0.0
T12=3166
SHA=$(gh api "repos/tailrocks/velnor-lab/commits/$RELEASE_TAG" --jq .sha)
LAB_PR=$(gh api "repos/tailrocks/velnor-lab/commits/$SHA/pulls" | jq --arg sha "$SHA" '[.[] | select(.merge_commit_sha == $sha)] | if length == 1 then .[0].number else error("expected one merged pull request") end')
```

`SHA` is the commit that the tag resolves to. `LAB_PR` is the one merged lab pull request whose squash-merge commit is `SHA`. t15q pushes the tag at that commit.

The lab workflows have these record IDs:

- `ci.yml` is workflow record `416796624` (CI), state `active`.
- `release.yml` is workflow record `424751341` (Release), state `disabled_manually` until t15q enables it.

### GEN_SHA and the handoff

`GEN_SHA` is the merge commit of the pull request that closed issue #3166 (t12, the generator that renders zigbuild). Derive it with the closing pull request of `T12`:

```sh
GEN_SHA_DERIVED=$(gh api graphql -f query="{repository(owner:\"tailrocks\",name:\"velnor-new\"){issue(number:$T12){timelineItems(itemTypes:[CLOSED_EVENT],first:10){nodes{... on ClosedEvent{closer{... on PullRequest{mergeCommit{oid}}}}}}}}}" --jq '[.data.repository.issue.timelineItems.nodes[].closer.mergeCommit.oid // empty] | if length == 1 then .[0] else error("expected one closing pull request") end')
```

The handoff is that commit and the `.github/workflows/release.yml` that the generator renders at it. Check both:

```sh
git -C "$ROOT" merge-base --is-ancestor "$GEN_SHA_DERIVED" origin/main || exit 1
test "$(git -C "$ROOT" grep -h -c -e '-- cargo zigbuild ' "$GEN_SHA_DERIVED" -- .github/workflows/release.yml)" = 4 || exit 1
```

At `GEN_SHA`, the generator renders four lines that run `cargo zigbuild`, one for each of the jobs `build-velnor-ci-linux-x64`, `build-velnor-ci-linux-arm64`, `build-velnor-gen-linux-x64` and `build-velnor-gen-linux-arm64`. The generator renders one build job for each binary and architecture. The lab release has one binary, `app`, so it holds two such lines (measurement 3 checks that count).

### Lab state (R22)

This plan assumes the state that t15qp leaves and t15q uses. After t15qp merges, lab `main` has the generated `ci.yml` (workflow record `416796624`, active), no `rust-ci.yml`, the Linux-only tag-push `release.yml` (workflow record `424751341`, still `disabled_manually`), zig 0.17.1 and cargo-zigbuild 0.24.1 in `mise.toml` with Linux lock rows, workspace version `0.0.0` and an unchanged helper pin. t15q enables `release.yml`, pushes the tag and disables the workflow again after recording the result, so its state is `disabled_manually`.

### Retry

There is no retry in this plan. A failed attempt keeps its tag, because the lab tag ruleset forbids updating or deleting tags. It also keeps its evidence and its `Verdict: FAIL`. A corrected qualification uses the next unused lab patch version and its own tag, from the Owner task that the manager files.

## Measurements

Every command block in this plan runs as a bash script under `set -euo pipefail`. Each check command also ends in `|| exit 1`, so a failed check stops the script with a non-zero status.

Each measurement writes one evidence file in `$EVID`. The file holds one JSON object with these keys:

- `status`: `pass`, `fail` or `not_run`.
- `observed`: the values that the commands printed, including the `jq` output.
- `reason`: required for `fail` and `not_run`, absent for `pass`.

Raw API responses are saved unchanged under `$EVID/api/`. A `not_run` record names the failed measurement in its `reason`. Measurement 1 has no input from another measurement. Measurement 2 uses `LAB_PR` and `SHA`. Measurement 3 uses the run from measurement 1. Measurements 5 and 6 use the assets from measurement 4. A failed measurement does not stop a measurement that does not depend on it.

A run whose `run_attempt` is above 1 was rerun. The plan judges attempt 1 only, and a rerun fails the measurement that observed it, with the reason `rerun observed`.

### 1. Run identity and attempt: `m1-run.json`

Confirm that the tag ref exists exactly. The result must be `refs/tags/lab-zigbuild-linux-v0.0.0`:

```sh
test "$(gh api "repos/tailrocks/velnor-lab/git/ref/tags/$RELEASE_TAG" --jq .ref)" = "refs/tags/$RELEASE_TAG" || exit 1
```

Poll the `release.yml` run list until one run has `head_branch` equal to the tag. The poll stops after 600 seconds, which is `DISCOVERY_SECONDS`. A timeout is recorded as `Verdict: FAIL` with the reason `no matching run observed by the deadline`.

```sh
DEADLINE=$(( $(date +%s) + 600 ))
while :; do
  gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/workflows/424751341/runs?event=push&per_page=100" > "$EVID/api/release-runs.json" || exit 1
  if [ "$(jq --arg t "$RELEASE_TAG" '[.[].workflow_runs[] | select(.head_branch == $t)] | length' "$EVID/api/release-runs.json")" -ge 1 ]; then break; fi
  [ "$(date +%s)" -lt "$DEADLINE" ] || { echo "no matching run observed by the deadline" >&2; exit 1; }
  sleep 15
done
RUN_ID=$(jq -r --arg t "$RELEASE_TAG" '[.[].workflow_runs[] | select(.head_branch == $t)] | if length == 1 then .[0].id else error("expected one run for the tag") end' "$EVID/api/release-runs.json") || exit 1
```

Wait until the run has `status` `completed`. The wait stops after 21600 seconds (6 hours). This limit is a safety limit only and is not part of the decision rule. A run never observed to complete within the limit is recorded with the status `not_run` and the reason `run did not complete within the safety limit`. The three evidence files below are saved only after the run completes:

```sh
DEADLINE=$(( $(date +%s) + 21600 ))
until [ "$(gh api "repos/tailrocks/velnor-lab/actions/runs/$RUN_ID" --jq .status)" = completed ]; do
  [ "$(date +%s)" -lt "$DEADLINE" ] || { echo "run did not complete within the safety limit" >&2; exit 1; }
  sleep 15
done
gh api "repos/tailrocks/velnor-lab/actions/runs/$RUN_ID" > "$EVID/api/run.json" || exit 1
gh api "repos/tailrocks/velnor-lab/actions/runs/$RUN_ID/attempts/1" > "$EVID/api/run-attempt.json" || exit 1
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/runs/$RUN_ID/attempts/1/jobs?per_page=100" > "$EVID/api/run-jobs.json" || exit 1
```

Pass requires `jq -e '.run_attempt == 1' "$EVID/api/run.json"` and `jq -e --arg sha "$SHA" '.head_sha == $sha' "$EVID/api/run-attempt.json"`:

```sh
jq -e '.run_attempt == 1' "$EVID/api/run.json" || exit 1
jq -e --arg sha "$SHA" '.head_sha == $sha' "$EVID/api/run-attempt.json" || exit 1
```

Wall seconds are the description `(updated_at - run_started_at)` of the attempt-1 response:

```sh
jq '(.updated_at | fromdateiso8601) - (.run_started_at | fromdateiso8601)' "$EVID/api/run-attempt.json"
```

Runner minutes are the sum of `ceil((completed_at - started_at) / 60)` over the jobs of `run-jobs.json` that were assigned a runner (`runner_id` not null):

```sh
jq '[.[].jobs[] | select(.runner_id != null) | ((((.completed_at | fromdateiso8601) - (.started_at | fromdateiso8601)) / 60) | ceil)] | add' "$EVID/api/run-jobs.json"
```

### 2. Required checks: `m2-required.json`

Judge the job named exactly `Required` on the attempt-1 jobs of two `ci.yml` runs. One run is the `pull_request` run for the lab pull request head. The other is the `push` run on `main` at `SHA`. A job named `Required` with an ignored-event suffix does not count.

```sh
PR_HEAD=$(gh api "repos/tailrocks/velnor-lab/pulls/$LAB_PR" --jq .head.sha)
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/workflows/416796624/runs?event=pull_request&head_sha=$PR_HEAD&per_page=100" > "$EVID/api/ci-pr-runs.json"
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/workflows/416796624/runs?event=push&head_sha=$SHA&per_page=100" > "$EVID/api/ci-push-runs.json"
CI_PR_RUN=$(jq -r '[.[].workflow_runs[]] | if length == 1 then .[0].id else error("expected one pull_request run") end' "$EVID/api/ci-pr-runs.json")
CI_PUSH_RUN=$(jq -r '[.[].workflow_runs[] | select(.head_branch == "main")] | if length == 1 then .[0].id else error("expected one push run on main") end' "$EVID/api/ci-push-runs.json")
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/runs/$CI_PR_RUN/attempts/1/jobs?per_page=100" > "$EVID/api/ci-pr-jobs.json"
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/runs/$CI_PUSH_RUN/attempts/1/jobs?per_page=100" > "$EVID/api/ci-push-jobs.json"
jq -r '.[].jobs[] | select(.name == "Required") | [.name, .conclusion] | @tsv' "$EVID/api/ci-pr-jobs.json"
jq -r '.[].jobs[] | select(.name == "Required") | [.name, .conclusion] | @tsv' "$EVID/api/ci-push-jobs.json"
jq -e --arg id "$CI_PR_RUN" '[.[].workflow_runs[] | select((.id | tostring) == $id) | .run_attempt] == [1]' "$EVID/api/ci-pr-runs.json" || exit 1
jq -e --arg id "$CI_PUSH_RUN" '[.[].workflow_runs[] | select((.id | tostring) == $id) | .run_attempt] == [1]' "$EVID/api/ci-push-runs.json" || exit 1
```

Pass requires exactly one `Required` row in each file, with conclusion `success`. Each run must also have `run_attempt` equal to 1, which the last two commands check.

### 3. Release workflow at the tag SHA: `m3-release-workflow.json`

Read the conclusion of attempt 1, which must be `success`, and the jobs of `run-jobs.json` from measurement 1:

```sh
jq -r '[.conclusion, .run_attempt, .head_sha] | @tsv' "$EVID/api/run-attempt.json"
jq -r '.[].jobs[] | select(.name | test("^build-app-linux-|^verify-family$|^publish-family$")) | [.name, .conclusion, (.runner_id | tostring), (.labels | join(","))] | @tsv' "$EVID/api/run-jobs.json"
```

Pass requires exactly four rows from the second command:

- `build-app-linux-x64` with conclusion `success`, a runner ID that is not `null`, and labels `ubuntu-24.04`;
- `build-app-linux-arm64` with conclusion `success`, a runner ID that is not `null`, and labels `ubuntu-24.04-arm`;
- `verify-family` with conclusion `success`; and
- `publish-family` with conclusion `success`.

The workflow file at `SHA` holds exactly two lines that run `cargo zigbuild` and no `cargo build` text. The first check is the literal pattern `run: cargo build`, which has no trailing space, so it also matches a bare `run: cargo build` at the end of a line. The second check matches `cargo build` anywhere in the file. It covers the quoted form `run: '... -- cargo build ...'` and any multi-line `run:` value:

```sh
test "$(git -C "$LAB" show "$SHA:.github/workflows/release.yml" | grep -c -F -- '-- cargo zigbuild ')" = 2 || exit 1
test "$(git -C "$LAB" show "$SHA:.github/workflows/release.yml" | grep -c -F -- 'run: cargo build')" = 0 || exit 1
test "$(git -C "$LAB" show "$SHA:.github/workflows/release.yml" | grep -c -F -- 'cargo build')" = 0 || exit 1
```

### 4. Published release: `m4-release.json`

Save the release record, then check that it is published and holds exactly four assets:

```sh
gh api "repos/tailrocks/velnor-lab/releases/tags/$RELEASE_TAG" > "$EVID/api/release.json"
jq -r '[.draft, (.assets | map(.name) | sort | join(" "))] | @tsv' "$EVID/api/release.json"
```

Pass requires the output `false` followed by a tab and `COMMIT SHA256SUMS app-aarch64-unknown-linux-musl.tar.gz app-x86_64-unknown-linux-musl.tar.gz`. The `jq` sort is in codepoint order, which equals `LC_ALL=C` for these ASCII names.

Download the four assets into `$D`, then check the tag ref and `COMMIT`:

```sh
gh release download "$RELEASE_TAG" --repo tailrocks/velnor-lab --dir "$D"
test "$(gh api "repos/tailrocks/velnor-lab/git/ref/tags/$RELEASE_TAG" --jq .ref)" = "refs/tags/$RELEASE_TAG" || exit 1
test "$(cat "$D/COMMIT")" = "$SHA" || exit 1
test "$(gh api "repos/tailrocks/velnor-lab/pulls/$LAB_PR" --jq .merge_commit_sha)" = "$SHA" || exit 1
```

The tag ref must be `refs/tags/lab-zigbuild-linux-v0.0.0` exactly. The content of `COMMIT` must equal `SHA`, and `SHA` must be the squash-merge commit of `LAB_PR`.

### 5. Attestations and checksums: `m5-attestations.json`

Verify the provenance attestation of each asset in `$D`. Stop at the first command that exits non-zero. Save each raw output under `$EVID/api/`:

```sh
for f in COMMIT SHA256SUMS app-x86_64-unknown-linux-musl.tar.gz app-aarch64-unknown-linux-musl.tar.gz; do
  gh attestation verify "$D/$f" --repo tailrocks/velnor-lab --signer-workflow tailrocks/velnor-lab/.github/workflows/release.yml --source-ref "refs/tags/$RELEASE_TAG" --format json > "$EVID/api/attestation-$f.json" || exit 1
  jq -e --arg u "https://github.com/tailrocks/velnor-lab/actions/runs/$RUN_ID/attempts/1" 'length >= 1 and all(.[]; .verificationResult.signature.certificate.runInvocationURI == $u)' "$EVID/api/attestation-$f.json" || exit 1
done
```

Pass requires every asset to exit 0 and every `jq -e` to exit 0. The `runInvocationURI` is the certificate field that names the run and attempt that produced the asset.

The authenticated `SHA256SUMS` is the `SHA256SUMS` file whose attestation verified above, so its digests come from the signed release. Check its lines in `$D`:

```sh
test "$(grep -c '' "$D/SHA256SUMS")" = 3 || exit 1
test "$(grep -Ev -c '^[0-9a-f]{64}  (COMMIT|app-(aarch64|x86_64)-unknown-linux-musl\.tar\.gz)$' "$D/SHA256SUMS")" = 0 || exit 1
test "$(cut -c 67- "$D/SHA256SUMS" | LC_ALL=C sort | paste -sd ' ' -)" = "COMMIT app-aarch64-unknown-linux-musl.tar.gz app-x86_64-unknown-linux-musl.tar.gz" || exit 1
(cd "$D" && shasum -a 256 --strict -c SHA256SUMS) || exit 1
```

The first command checks that the file has three lines. The second checks that every line matches the pattern. The third checks the uniqueness of the names: the names in column 67 onward, sorted under `LC_ALL=C`, must equal the three expected names, each once. The fourth checks the digests of the attested archives and `COMMIT`.

### 6. ELF inspection: `m6-elf.json`

The archive of each architecture holds exactly one regular member, `app`. The `app` file is an ELF of the expected machine and of type `EXEC` or `DYN`, with a nonzero entry point, an executable `LOAD` segment, no `INTERP` program header and no `NEEDED` dynamic entry.

Run this command with `$D` set to the download directory. Save its exit code, stdout and stderr in the evidence file:

```sh
docker run --rm -v "$D:/d:ro" ubuntu:24.04 sh -ec 'apt-get update -qq; apt-get install -y -qq binutils >/dev/null; for t in x86_64:X86-64 aarch64:AArch64; do a=/d/app-${t%%:*}-unknown-linux-musl.tar.gz; test "$(tar -tzf "$a")" = app; w=$(mktemp -d); tar -xzf "$a" -C "$w" app; test -f "$w/app" -a -x "$w/app"; h=$(readelf -hW "$w/app"); l=$(readelf -lW "$w/app"); d=$(readelf -dW "$w/app"); printf "%s\n" "$h" | grep -Eq "Machine: .*${t##*:}"; printf "%s\n" "$h" | grep -Eq "Type: +(EXEC|DYN)"; printf "%s\n" "$h" | grep -Eq "Entry point address: +0x[0-9a-f]*[1-9a-f]"; printf "%s\n" "$l" | grep -Eq "LOAD.* R E "; if printf "%s\n" "$l" | grep -q INTERP; then exit 1; fi; if printf "%s\n" "$d" | grep -q NEEDED; then exit 1; fi; done'
```

Each `readelf` runs and must succeed before its output is tested, so an inspection failure cannot pass as a missing match. Pass requires exit code 0, which means both architectures pass.

## Decision rule

Verdict is PASS only when all of these hold. Each clause names the evidence file that shows it.

1. `Required` of the lab's generated `ci.yml` succeeded on the lab pull request head and, in a `push` run, on the exact squash-merge SHA of that pull request, judged on the jobs of that run's attempt, not on the overall run conclusion (`m2-required.json`).
2. Attempt 1 of the `release.yml` tag-push run for `lab-zigbuild-linux-v0.0.0` at that SHA is a success, with its two `build-app-linux-*` jobs (`linux-x64` on `ubuntu-24.04`, `linux-arm64` on `ubuntu-24.04-arm`, non-null runner IDs) successful and the workflow at that SHA holding exactly two lines where `-- cargo zigbuild` is followed by a space, and no `run: cargo build` line and no other `cargo build` text in that file (both checks of measurement 3), and `verify-family` and `publish-family` successful (`m1-run.json`, `m3-release-workflow.json`).
3. The published release holds exactly `app-x86_64-unknown-linux-musl.tar.gz`, `app-aarch64-unknown-linux-musl.tar.gz`, `SHA256SUMS` and `COMMIT`. The tag and `COMMIT` resolve to the SHA (`m4-release.json`).
4. Every asset has a verified provenance attestation whose certificate run invocation URI is `https://github.com/tailrocks/velnor-lab/actions/runs/<RUN_ID>/attempts/1`. Every line of the authenticated `SHA256SUMS` matches `^[0-9a-f]{64}  (COMMIT|app-(aarch64|x86_64)-unknown-linux-musl\.tar\.gz)$`, the three expected names appear exactly once (sorted under `LC_ALL=C`), and `shasum -a 256 --strict -c SHA256SUMS` succeeds in `$D` (`m5-attestations.json`).
5. The archive of each architecture holds exactly one regular executable member `app` that is an ELF of the expected machine and of type `EXEC` or `DYN`, with a nonzero entry point, an executable `LOAD` segment, no `INTERP` and no `NEEDED` (`m6-elf.json`).

Anything else is `Verdict: FAIL`. That includes a rerun, a missed discovery deadline, a failed command and a `not_run` record. A FAIL is recorded with its evidence, and the experiment closes. Under R25, t28 and t28v gate on `Verdict: PASS` and stay blocked on a FAIL, and the manager files an Owner task with the evidence.

## Fields

The fields are read as data, never sourced. Each line below is one `KEY=value` pair with no spaces. A command collects the lines that begin with each key and compares the result with a one-element array that holds the exact expected line. Two matching lines fail the comparison, because the collected result then has two lines.

```text
GEN_SHA=53c547fd9ae7cb16a8c58d3773554026937b6d63
TAG=lab-zigbuild-linux-v0.0.0
ATTEMPT=1
DISCOVERY_SECONDS=600
```

Check the fields in this plan with this command, run from `$ROOT`:

```sh
P="$ROOT/docs/research/zigbuild-linux-release/plan.md"
for kv in 'GEN_SHA=53c547fd9ae7cb16a8c58d3773554026937b6d63' 'TAG=lab-zigbuild-linux-v0.0.0' 'ATTEMPT=1' 'DISCOVERY_SECONDS=600'; do
  test "$(grep -E "^${kv%%=*}=" "$P")" = "$kv" || exit 1
done
test "$GEN_SHA_DERIVED" = 53c547fd9ae7cb16a8c58d3773554026937b6d63 || exit 1
```

The plan contains no verdict.
