# Draft: Homebrew tap support for Rust CLI binaries in velnor-gen

Status: draft for review. Written 2026-11-28. Nothing is implemented.

## Owner decisions (2026-11-28) — these override the sections below

1. **Brew only.** taskrock is distributed only through `tailrocks/homebrew-tap` and installed with `brew install tailrocks/tap/taskrock`. No mise entry for it; essential-mise-config drops the `cargo:` taskrock pin (it shadows `/opt/homebrew/bin/taskrock`).
2. **No Apple runners. velnor-gen builds every selected platform and arch on Linux with cargo-zigbuild.**

Evidence (local experiment, `zigbuild-experiment.sh`): taskrock at Rust 1.100.0, zig 0.17.1, cargo-zigbuild 0.24.1 in a Linux arm64 container built aarch64/x86_64-apple-darwin and aarch64/x86_64-unknown-linux-musl in one call, 54 s, no macOS SDK. The arm64 Mach-O is `adhoc,linker-signed`, passes `codesign --verify --strict` after `strip = true`, runs on macOS. Installed through a local tap with `brew install`: no `com.apple.quarantine` (only `com.apple.provenance`), runs, `brew test` passes. A copy with a browser quarantine xattr is killed (exit 137, `spctl` rejected), so only the formula route is supported. Open: x86_64-darwin not executed (no Rosetta on the test Mac); binary declared `minos 15.0`, so pin `MACOSX_DEPLOYMENT_TARGET` (e.g. 11.0).

What decision 2 means for velnor-gen:
- Build target decoupled from build host: a release target type (`linux-x64`, `linux-arm64`, `macos-arm64`, `macos-x64`, with libc for Linux) separate from `velnor-model::Platform`, which stays the helper-lock / runner type.
- All archives built on Linux runners with `cargo zigbuild --locked --target …`; zig and cargo-zigbuild pins required in mise.toml/mise.lock (reuse the image-path check, `velnor-gen/src/image.rs:179-202`). `musl-tools` and the native `macos-15` path go away (migrate the 14 samples, delete the old path; no compatibility mode).
- One packing and checksum path (GNU tar, `sha256sum`) for every target.
- Deployment-target key with a default, rendered as `MACOSX_DEPLOYMENT_TARGET`.
- Smoke: Linux targets run natively; macOS targets get a helper check of the Mach-O (arch, valid ad-hoc/linker signature, minos) instead of execution. Installing and running is proven by the tap's `brew test`.
- Windows is out of scope (zigbuild does not cover `*-pc-windows-msvc`).

3. **velnor-gen generates everything, and the tap updates itself as `github-actions[bot]`** (research 2026-11-28; pattern used by Muvon/homebrew-tap and rustfs/homebrew-tap, both Rust):
- `GITHUB_TOKEN` is limited to its own repository, so the write runs **in the tap**: a velnor-gen-generated `update-formula.yml` in `tailrocks/homebrew-tap`, `permissions: contents: write`, using the tap's own `GITHUB_TOKEN`; commits as `github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>`, direct to `main`, `concurrency` per formula, idempotent (no-op when the version and bytes match, refuse older versions).
- Triggers: `workflow_dispatch` (inputs `repo`, `tag`) from the producer for low latency, plus a `schedule` reconciler (e.g. every 6 h) that lists each allowlisted producer's latest release, to catch missed dispatches. Add a keep-alive so GitHub doesn't disable the schedule after 60 days without activity in a public repository.
- Producer credential: a GitHub App installed only on the tap with only `actions: write`. The producer's last release job mints a token from it and runs `gh workflow run update-formula.yml -R tailrocks/homebrew-tap -f repo=… -f tag=…`. That token can start the tap workflow but cannot write code.
- The tap holds the allowlist (`.velnor/homebrew.toml`: formula ↔ source repo, signer workflow, assets, `depends_on`); formula text comes from Cargo metadata as escaped Ruby literals, fixed test block (`--version` + one configured argv).
- Before committing, the tap workflow: verifies `gh attestation verify` against the allowlisted repo and signer workflow, checks `SHA256SUMS` and each archive digest, checks each macOS Mach-O (arch, signature, minos), renders the formula, runs `brew style`/`brew audit`, and `brew install` + `brew test` of the Linux block on the Linux runner. Commits made with `GITHUB_TOKEN` trigger no tap CI, so the update workflow itself is the gate.
- `brew bump` handles one URL/hash pair only, so velnor-ci renders the multi-platform formula itself.

## Problem

`taskrock` (tailrocks/taskrock, a pure-Rust CLI, one crate `crates/taskrock`, public repo) is installed with `cargo install` through mise (`essential-mise-config/config.development-rust.toml`: `"cargo:https://github.com/tailrocks/taskrock" = { version = "tag:v0.4.0", crate = "taskrock" }`). `mise activate zsh` puts the versioned install dir (`~/.local/share/mise/installs/cargo-https-github-com-tailrocks-taskrock/tag-v0.3.0/bin`) on PATH. Agent sessions (Claude Code shell snapshots under `~/.claude2/shell-snapshots/`) freeze PATH at session start, so after a pin bump long-running agent sessions keep running the old binary. The taskrock plugin skills refuse a tool version that does not match (0.4.x gate), so stale sessions break.

Goal: ship taskrock as prebuilt binaries through a Homebrew tap, so `/opt/homebrew/bin/taskrock` is a stable path and `brew upgrade` replaces it in place. Do it as a reusable velnor-gen feature, since tailrocks repos' CI is generated by velnor-gen (tailrocks/velnor-new).

## Reference: how morajabi/poo + morajabi/homebrew-tap do it (verified 2026-11-28 with gh api)

- One hand-written `.github/workflows/release.yml`, trigger `push: tags: ['v*.*.*']` + `workflow_dispatch`. No release-plz / cargo-dist / goreleaser. Version stamped into Cargo.toml at build time from the tag.
- Linux CLIs built natively: `ubuntu-24.04` (x86_64-unknown-linux-gnu), `ubuntu-24.04-arm` (aarch64-unknown-linux-gnu), ~1.5 min each.
- macOS CLIs (aarch64 + x86_64 apple-darwin, thin, not lipo'd) built on `macos-26` in the same job as a Swift menu-bar app, Developer ID signed (`codesign --options runtime --timestamp`), notarized via `xcrun notarytool` (bare binaries can't be stapled). Falls back to ad-hoc `codesign --sign -` without secrets. No zig.
- Assets: `poo-<triple>.tar.gz` ×4, `Poo.app.zip`, `latest.json` (sha256 map), `SHA256SUMS`, `appcast.xml`. No attestations.
- Tap update: `homebrew` job in poo's release.yml, after publish. Clones tap with SSH write deploy key (`HOMEBREW_TAP_DEPLOY_KEY`), runs `scripts/homebrew.sh` which downloads `latest.json` from the release and seds `VERSION`/`SHA_*` placeholders in `packaging/homebrew/poo.rb` template; fails on non-64-char hash or leftover placeholder; commits and pushes to tap `main`; no-op if unchanged; warns+exit 0 if secret missing.
- Formula: header "Generated from packaging/homebrew in morajabi/poo for v0.1.19. Do not edit here.", `on_macos`/`on_linux` × `on_arm`/`on_intel` url+sha256, `bin.install "poo"`, test block `--version` + one functional command. No version line, no livecheck, no bottles. Tap has no CI.
- v0.1.19 run: ~15m43s end to end; macos-26 job 10m20s (app build ~8.5 min, notarize ~65 s); tap job 12 s.

## What velnor-gen has today (velnor-new origin/main a53dc40185)

- `.velnor/release.toml` drives `crates/velnor-gen/src/release.rs` → `velnor-release::ReleasePlan::read` (`crates/velnor-release/src/plan.rs:173`) → `velnor-render::render_release` (`crates/velnor-render/src/release.rs:45`) → `.github/workflows/release.yml`.
- `[[binaries]]` keys: platforms, optional_platforms, format (archive|raw), target (musl|gnu), profile, asset_name, bins, include, smoke. Family keys: family_tag, family_trigger (tag_push), attest, checksums_file, commit_file, `[[checks]]`.
- Platforms: `linux-x64` → ubuntu-24.04, `linux-arm64` → ubuntu-24.04-arm, `macos-arm64` → `macos-15` / aarch64-apple-darwin (`crates/velnor-render/src/release_binaries.rs:61-68`, `generator/CONFIG.md:778-782`). `platforms` defaults to `Platform::ALL` incl. macos-arm64 (`crates/velnor-release/src/velnor_config.rs:252`). velnor-new's own release.toml lists only linux platforms.
- Plain `cargo build --locked --target <triple>`; musl via musl-tools. zig/cargo-zigbuild used only for container images (`crates/velnor-render/src/image_build.rs:321`, pin check `crates/velnor-gen/src/image.rs:179-202`).
- Reproducible tar, SHA256SUMS + BINARY-SHA256SUMS + COMMIT, `actions/attest-build-provenance` + `gh attestation verify`, publish via `velnor-ci release publish` with release GitHub App token (secrets RELEASE_APP_ID / RELEASE_APP_PRIVATE_KEY in `release` environment, token scoped to current repo, `crates/velnor-render/src/release_steps.rs:125-150`).
- No Homebrew/tap code in any current crate. `Platform` (`crates/velnor-model/src/helper.rs:76`) is shared with the helper lock (`crates/velnor-rust/src/lock.rs:324-331`); macOS packing/checksum chosen by `Platform::MacosArm64` = "built on a mac" (`release_assets.rs:196,203`, `release_raw.rs:27`). No x86_64-darwin variant.
- Rules: generated `run:` = one command, logic in helper (`docs/goals.md` rule 9); publishing job checks out and runs no repo code (rule 13, `docs/hard-decisions.md` §8); optional keys absent ⇒ byte-identical output (`generator/CONFIG.md:763`), enforced by golden test over `generator/samples/*/expected/`; one new sample per behavior (`generator/TESTING.md`).
- Decisions: PR #1529 (owner, 2026-11-19) removed all macOS builds and the Homebrew formula from velnor-new's pipelines ("macOS runners slow to get and slow to run, and nobody uses the outputs"). #1460 closed: Homebrew tap dropped. `docs/proposed/homebrew-adoption-design.md`, `binary-release-contract.md`, `native-homebrew-merge-contract.md`, `docs/release-publication-decisions.md` Homebrew sections were written for the deleted velnor-actions engine.
- taskrock: CI is velnor-gen output (`.velnor/rust-ci.toml`), no release.toml, no release-plz.toml, no release environment; tags v0.1.0..v0.4.0; v0.4.0 release has no assets; mise.toml already has darwin + linux gnu rust targets and an `mbx` cargo wrapper.

## Proposed design

### Phase 1 — taskrock ships binaries (no velnor-gen change)
- taskrock adds `.velnor/release.toml`: `family_tag = "v{{ version }}"`, `family_trigger = "tag_push"`, `attest = true`, `[[binaries]] package = "taskrock"`, `platforms = ["linux-x64", "linux-arm64", "macos-arm64"]`.
- Also required by velnor-gen: `release-plz.toml` listing taskrock `release = false`, release-plz pinned in mise.toml/mise.lock, a `release` environment with release App secrets, App installed.
- One macos-15 job per release (rare) accepted as cheap; #1529's concern was per-CI-run macOS.

### Phase 2 — `[homebrew]` table in release.toml (new velnor-gen feature)
- Keys: `tap` (e.g. `tailrocks/homebrew-tap`), `formula`, `desc`, `homepage`, `license`, `test` (args for the test block). Absent ⇒ byte-identical output.
- New job after `publish-family`, no checkout, one command `velnor-ci release homebrew …`: reads SHA256SUMS of the just-published release, renders formula (one on_macos/on_linux × on_arm/on_intel block per configured platform), "Generated, do not edit" header, refuses missing hash, no-op if unchanged.
- One shared org tap `tailrocks/homebrew-tap` (existing per-project taps: homebrew-tablerock, -holla, -parallax, -ruxel, -velnor-legacy).
- Tap write: release GitHub App installed on the tap repo, token minted for the tap repo only.
- New velnor-ci subcommand ⇒ helper release + `pin-helper` bump in consumers.

### Phase 3 — optional
- Build darwin from Linux via cargo-zigbuild to drop the macos runner. Needs a target type decoupled from `Platform`; smoke tests can't run cross-built binaries.
- x86_64-apple-darwin only if Intel Macs matter.

Then essential-mise-config switches to `"brew:tailrocks/tap/taskrock" = "latest"`.

### Unverified assumption
Homebrew formula downloads are not quarantined, so the linker's ad-hoc signature suffices for an unsigned CLI; Developer ID + notarization is unnecessary for a formula. Needs one real install test.

## Open owner decisions
1. Re-admit Homebrew as an opt-in velnor-gen feature despite #1529? (goals.md / hard-decisions.md / docs/proposed Homebrew contracts need explicit approval.)
2. macOS build on macos-15 runner vs zigbuild from Linux.
3. One shared tap vs per-project taps.
4. Tap write via release App on the tap repo vs deploy key.
5. Direct push to tap main vs PR gated by brew audit/test.
