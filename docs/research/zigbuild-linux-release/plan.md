# Linux-only zigbuild release trial

## Question

Does a release of `tailrocks/velnor-lab` with `platforms = ["linux-x64", "linux-arm64"]` and `target = "musl"`, built on `ubuntu-24.04` (x86_64) and `ubuntu-24.04-arm` (aarch64) with `cargo zigbuild` by the release workflow that the `velnor-gen` generator renders at `GEN_SHA`, publish two attested archives, `SHA256SUMS` and `COMMIT` from a tag push, with `Required` green on the exact lab commit?

The trial measures wall time and runner minutes and records them as description. It has no time threshold.

This preregistration implements Goals rule 14 for the Linux zigbuild release path. The question, the measurements and the decision rule are merged to `velnor-new` `main` before the lab changes or the tag push. The lab configuration is prepared by t15qp, the tag push and the run are done by t15q. The Docker experiments of 2026-11-28 showed that zig 0.17.1 and cargo-zigbuild 0.24.1 build the macOS targets from Linux in 80 seconds. This trial is the live check before the first tools release (t28) uses the path.

## Setup and state

This plan assumes the lab state that t15qp leaves and t15q uses:

- Lab `main` holds the generated `ci.yml` (workflow active), no `rust-ci.yml`.
- Lab `main` holds the Linux-only tag-push `release.yml`, which stays `disabled_manually` until t15q enables it.
- `mise.toml` pins `zig` 0.17.1 and `cargo-zigbuild` 0.24.1 with Linux lock rows.
- The workspace version is `0.0.0`, and the helper pin is unchanged.

t15q enables `release.yml`, pushes the tag `lab-zigbuild-linux-v0.0.0` and records the evidence. Then t15q disables `release.yml` again, so its state is `disabled_manually`.

`GEN_SHA` is the merge commit of the pull request that closed issue #3166 (t12, the generator that renders zigbuild). It is `53c547fd9ae7cb16a8c58d3773554026937b6d63`, the merge commit of pull request #3371. At that commit, `.github/workflows/release.yml` holds four lines that run `cargo zigbuild` (the rendered form is `run: 'mise exec ''zig@0.17.1'' ''aqua:rust-cross/cargo-zigbuild@0.24.1'' -- cargo zigbuild ...'`) and no line that runs `cargo build`.

There is no retry. A failed attempt keeps its tag, because the lab tag ruleset forbids updating or deleting tags, and it keeps its evidence and its `Verdict: FAIL`. A corrected qualification uses the next unused lab patch version and its own tag, from the Owner task that the manager files.

## Measurements

Each measurement is saved as a file under `docs/research/zigbuild-linux-release/raw/` by t15q. Commands are run in the directory that holds the evidence.

### 1. Run identity and attempt

Find the run of `release.yml` for the tag ref `refs/tags/lab-zigbuild-linux-v0.0.0`. The owner finds the run within 600 seconds after the tag ref is confirmed (`DISCOVERY_SECONDS=600`). A discovery timeout is recorded as `Verdict: FAIL` with the reason `no matching run observed by the deadline`.

Save the attempt and its jobs:

```sh
gh api repos/tailrocks/velnor-lab/actions/runs/$RUN_ID/attempts/1 > run-attempt.json
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/runs/$RUN_ID/attempts/1/jobs?per_page=100" > run-jobs.json
```

Wall seconds are `updated_at - run_started_at` of the attempt-1 response in `run-attempt.json`.

Runner minutes are the sum of `ceil((completed_at - started_at) / 60)` over the jobs in `run-jobs.json` that were assigned a runner (`runner_id` not null).

### 2. Required checks

Save the check runs of `Required` for the lab pull request head and, in the `push` run, for the exact squash-merge SHA of that pull request. Judge them on the jobs of that run's attempt, not on the overall run conclusion.

### 3. Release workflow at the tag SHA

Verify that the attempt-1 run of `release.yml` concluded `success`, that its two `build-app-linux-*` jobs (`linux-x64` on `ubuntu-24.04`, `linux-arm64` on `ubuntu-24.04-arm`, each with a non-null runner ID) concluded `success`, and that `verify-family` and `publish-family` concluded `success`.

At the tag SHA, the workflow file holds exactly two lines that run `cargo zigbuild` and no line that runs `cargo build`:

```sh
git show "$SHA:.github/workflows/release.yml" | grep -c -F -- '-- cargo zigbuild '
git show "$SHA:.github/workflows/release.yml" | grep -c -F -- 'cargo build '
```

The first command prints `2` and the second prints `0`.

### 4. Published release

The published release for `lab-zigbuild-linux-v0.0.0` holds exactly the assets `app-x86_64-unknown-linux-musl.tar.gz`, `app-aarch64-unknown-linux-musl.tar.gz`, `SHA256SUMS` and `COMMIT`. The tag and the content of `COMMIT` resolve to the tag SHA.

### 5. Attestations and checksums

Download the four assets into one new, empty directory `$D`.

Every asset has a verified provenance attestation whose certificate run invocation URI is `https://github.com/tailrocks/velnor-lab/actions/runs/<RUN_ID>/attempts/1`.

Every line of the authenticated `SHA256SUMS` matches this pattern:

```text
^[0-9a-f]{64}  (COMMIT|app-(aarch64|x86_64)-unknown-linux-musl\.tar\.gz)$
```

The three expected names (`COMMIT`, `app-x86_64-unknown-linux-musl.tar.gz` and `app-aarch64-unknown-linux-musl.tar.gz`) appear exactly once each in `SHA256SUMS`, which is sorted under `LC_ALL=C`. The check then runs in `$D`:

```sh
shasum -a 256 --strict -c SHA256SUMS
```

The command must succeed in the one download directory that holds the attested assets.

### 6. ELF inspection

The archive of each architecture holds exactly one regular executable member, `app`. The `app` file is an ELF of the expected machine and of type `EXEC` or `DYN`, with a nonzero entry point, an executable `LOAD` segment, no `INTERP` program header and no `NEEDED` dynamic entry.

Run this command with `$D` set to the download directory:

```sh
docker run --rm -v "$D:/d:ro" ubuntu:24.04 sh -ec 'apt-get update -qq; apt-get install -y -qq binutils >/dev/null; for t in x86_64:X86-64 aarch64:AArch64; do a=/d/app-${t%%:*}-unknown-linux-musl.tar.gz; test "$(tar -tzf "$a")" = app; w=$(mktemp -d); tar -xzf "$a" -C "$w" app; test -f "$w/app" -a -x "$w/app"; h=$(readelf -hW "$w/app"); l=$(readelf -lW "$w/app"); d=$(readelf -dW "$w/app"); printf "%s\n" "$h" | grep -Eq "Machine: .*${t##*:}"; printf "%s\n" "$h" | grep -Eq "Type: +(EXEC|DYN)"; printf "%s\n" "$h" | grep -Eq "Entry point address: +0x[0-9a-f]*[1-9a-f]"; printf "%s\n" "$l" | grep -Eq "LOAD.* R E "; if printf "%s\n" "$l" | grep -q INTERP; then exit 1; fi; if printf "%s\n" "$d" | grep -q NEEDED; then exit 1; fi; done'
```

Each `readelf` runs and must succeed before its output is tested, so an inspection failure cannot pass as a missing match. The command exits 0 only when both architectures pass.

## Decision rule

Verdict is PASS only when all of these hold:

1. `Required` of the lab's generated `ci.yml` succeeded on the lab pull request head and, in a `push` run, on the exact squash-merge SHA of that pull request, judged on the jobs of that run's attempt, not on the overall run conclusion.
2. Attempt 1 of the `release.yml` tag-push run for `lab-zigbuild-linux-v0.0.0` at that SHA concluded `success`. Its two `build-app-linux-*` jobs (`linux-x64` on `ubuntu-24.04`, `linux-arm64` on `ubuntu-24.04-arm`, non-null runner IDs) concluded `success`, and `verify-family` and `publish-family` concluded `success`. The workflow at that SHA holds exactly two lines that run `cargo zigbuild` and no line that runs `cargo build`.
3. The published release holds exactly `app-x86_64-unknown-linux-musl.tar.gz`, `app-aarch64-unknown-linux-musl.tar.gz`, `SHA256SUMS` and `COMMIT`. The tag and `COMMIT` resolve to the SHA.
4. Every asset has a verified provenance attestation whose certificate run invocation URI is `https://github.com/tailrocks/velnor-lab/actions/runs/<RUN_ID>/attempts/1`. Every line of the authenticated `SHA256SUMS` matches the pattern of Measurement 5, the three expected names appear exactly once (sorted under `LC_ALL=C`), and `shasum -a 256 --strict -c SHA256SUMS` succeeds in the one download directory that holds the attested assets.
5. The archive of each architecture passes the ELF inspection of Measurement 6.

Anything else is `Verdict: FAIL`. A FAIL is recorded with its evidence, and the experiment closes. t28 and t28v gate on `Verdict: PASS` and stay blocked on a FAIL. The manager files an Owner task with the evidence.

## Fields

The fields are read as data, never sourced. A command collects the lines that begin with each key and compares the result with a one-element array that holds the exact expected line.

```text
GEN_SHA=53c547fd9ae7cb16a8c58d3773554026937b6d63
TAG=lab-zigbuild-linux-v0.0.0
ATTEMPT=1
DISCOVERY_SECONDS=600
```
