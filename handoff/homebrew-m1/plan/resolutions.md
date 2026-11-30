# Resolutions after the GPT-6.2-Sol review round 1 (2026-11-28)

These override breakdown.md and design.md where they differ. Review files: plan-review/out/A-<key>.md (tailrocks plan) and B-<key>.md (jackin plan). Every verified finding there is applied as its `Fix:` says, unless it conflicts with an owner decision or with R1–R10 below; such conflicts are listed, not silently dropped.

## R1 (owner decision, 2026-11-28): the tap is updated through pull requests, never by direct push
- `.github/workflows/update-formula.yml` (generated) keeps its triggers (workflow_dispatch inputs `formula`, `tag`; 6-hourly schedule; keep-alive) and has two jobs:
  - `update`: `permissions: contents: read, attestations: read`. Runs `velnor-ci homebrew update` (verifies releases, renders formulas). Uploads only the changed regular files `Formula/<configured name>.rb` as artifact `formulas` with the pinned upload action; outputs `any_changed` and the artifact id. Runs no brew and no downloaded binary.
  - `propose`: `needs: update`, `if: needs.update.outputs.any_changed == 'true'`, `permissions: contents: write, pull-requests: write, actions: write`. No checkout of repo scripts beyond what `homebrew propose` needs, no brew, no downloaded binary, no Formula Ruby evaluation. Downloads artifact `formulas` by id (`digest-mismatch: error`), validates every path is `Formula/<allowlisted name>.rb` and a regular file, then runs `velnor-ci homebrew propose` (replaces `velnor-ci homebrew commit` everywhere).
- `velnor-ci homebrew propose` (T23 now builds this instead of `commit`): for each changed formula, branch `velnor/formula/<name>` from the default branch, one commit with message `<name> <version>` and trailer `Signed-off-by: github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>`, author and committer `github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>`; pushes with `--force-with-lease` only to refs under `refs/heads/velnor/formula/` (refuses any other ref); opens the PR (title `<name> <version>`, base the default branch) or updates the open one for that branch; enables auto-merge (squash) via GraphQL `enablePullRequestAutoMerge`; then dispatches `.github/workflows/formula-check.yml` on that branch (`POST /repos/{tap}/actions/workflows/formula-check.yml/dispatches`, ref = the branch), because GITHUB_TOKEN-created PRs start no workflows. The token goes only through env to git/gh, never argv or URL. No-op when the branch already holds identical bytes and the PR is open.
- New generated workflow `.github/workflows/formula-check.yml` (written by velnor-gen in every tap, next to update-formula.yml): `on: pull_request` (all paths) and `workflow_dispatch`; `permissions: contents: read, attestations: read`; one job `formula-checks` named `Formula checks` on `ubuntu-24.04`: install the pinned helper, `velnor-ci homebrew verify --base <default branch>` (for every `Formula/*.rb` changed against the base: re-run the verification and rendering of `homebrew update` for the tag its url names and require byte equality; refuse a formula not in the allowlist; refuse a change outside `Formula/` only if it touches `.velnor/homebrew.toml` or `.github/workflows/` together with a formula), then for each changed formula: `brew trust --formula <ref>` (and each `conflicts_with` peer, Homebrew 7 tap trust), `brew style`, `brew audit --strict`, `brew install`, `brew test`, `brew uninstall`. With no changed formula the job prints `no formula changed` and succeeds. Each step one command.
- The tap's `protect-main` keeps PR-only merges: squash, linear history, required checks `Formula checks` and `DCO` (plus the tap's existing `Required` where the tap already has velnor rust-ci CI), no bypass actors. Repo setting: allow auto-merge; allow squash merge; delete branch on merge. The tailrocks tap task (T29) and jackin tap task (TJ4) set these; nobody's access is reduced (superseded owner question).
- A new experiment task T20 (E2, repo tailrocks/velnor-lab, cicd / code, gpt-6-luna high → gpt-6.2-sol high, before T23/T24): question, measurements and decision rule written before the run: a workflow with only GITHUB_TOKEN creates a branch + signed-off commit, opens a PR, enables auto-merge, dispatches a check workflow on the branch whose job is a required check of a ruleset; measure: the check attaches to the PR head, auto-merge merges, merge commit author/committer, DCO result. Decision rule: all pass → R1 as written; any fail → stop and the manager files an owner task with the evidence. T23 and T24 are blocked by T20.

## R2 Homebrew tap trust
Every brew command on a tap formula runs after `brew trust --formula <owner>/<tap>/<name>` (and its `conflicts_with` peers). Only in `formula-check.yml`.

## R3 Version hint for prefixed tags
`Version.detect` returns `64-…` for x86_64 assets under `tools-v…` tags (A-t51 evidence). For `TagForm::Prefixed`, render each `url` with the version hint exactly as A-t51's Fix says; `V`/`Bare` unchanged; preview keeps its `version` line.

## R4 Formula layout follows brew style
`depends_on` right after `license`, sorted case-insensitively, omitted when empty; then platform blocks; `conflicts_with` after them (A-t22, A-t44).

## R5 Release tasks are split: version PR (Task) + tag and verify (Owner)
A taskrock Task closes when its PR merges, and only the owner may push `v*`/`tools-v*` tags. So each release becomes a Task that opens the version PR with pre-merge checks only (`Version: <x>` first line of the body), and an Owner task, blocked by it, that pushes the tag and runs the post-release checks. Applies to t33 (new key t33v for the PR task, t33 becomes Owner), t53 (t53v + t53), tj3 (tj3v + tj3), and t28 if its release is post-merge (follow A-t28).

## R6 Release Apps
velnor-release App gains Administration read/write, Actions, Checks, Commit statuses read-only (A-o31 Fix) — owner task O21 (or o31) does it, with the JWT check box. jackin-project uses its own private `jackin-release` App (B-oj1 Fix); velnor-gen gets a new top-level release.toml key `release_app_slug` (default `velnor-release`) — new task T17 in E1 (tailrocks-cicd-engineer / tailrocks-security-reviewer, gpt-6.1-terra high → gpt-6.2-sol high), blocked by T16, blocking T27 and T28. TJ2 sets `release_app_slug = "jackin-release"`.

## R7 macOS runner needs the helper on macOS
Follow A-t13's Fix: restore the `macOS-ARM64` branch of `actions/setup-velnor/action.yml`, refuse a macos_runner job whose pin lacks the macos-arm64 digest. The first pin with macOS helper archives is the T53 release, so jackin's TJ2 and TJ4 pin that release (block on T53's Owner task, not T28), per B-tj2 Fix (prebuilt `github:tailrocks/velnor-new` with macOS assets; jackin keeps Rust 1.99.1).

## R8 Preview provenance and pruning
A-e4 Fixes: preview verification resolves `refs/tags/preview-<sha>` to the sha and passes `--source-ref refs/heads/<default branch>` plus both digests; pruning with a tap runs after the tap PR for each preview formula has merged or is skipped, and never deletes a tag that a formula on the tap's default branch still references.

## R9 jackin: tj1 is dropped (owner, 2026-11-28)
`/usr/bin/open` would put OAuth state in argv; jackin keeps `webbrowser`. Delete tj1.md and every reference/blocker to it. The macOS runner builds jackin as-is.

## R10 Pinned-helper, sample and golden findings
Apply them per task as the Fix says (helper-gate NEXT values, sample pins above floors, record-sample inputs, lifetimes, test compile fixes).

# Resolutions after review round 2 (2026-11-29). These override R1–R10 where they differ.
Round-2 reviews: plan-review/out2/A-<key>.md and B-<key>.md. Apply every verified finding as its Fix says unless it conflicts with an owner decision or R1–R19.

## R11 (owner, 2026-11-29): formula PRs are opened by a tap-only bot App, not GITHUB_TOKEN
GitHub documents that `workflow_dispatch` checks cannot satisfy a branch ruleset's required checks and that GITHUB_TOKEN-created PRs start no `pull_request` runs. So:
- One App per org: `tailrocks-tap-bot` (installed only on tailrocks/homebrew-tap) and `jackin-tap-bot` (only on jackin-project/homebrew-tap). Repository permissions Contents: read and write, Pull requests: read and write, Metadata: read; nothing else; webhook off; "Only on this account". Its Client ID and private key are **repository** secrets of the tap only: `TAP_BOT_APP_ID`, `TAP_BOT_APP_PRIVATE_KEY`. Owner tasks: o21 (tailrocks) and oj1 (jackin-project) create it with the JWT installation check. The producer-side dispatch App (`TAP_DISPATCH_*`, Actions: write) stays as is.
- The `propose` job has `permissions: contents: read`; it mints the bot token with the existing `velnor-ci app-token --owner=<tap owner> --repository=<tap repo> --permission=contents:write --permission=pull-requests:write` (env `VELNOR_APP_CLIENT_ID` / `VELNOR_APP_PRIVATE_KEY` from the two secrets), runs `velnor-ci homebrew propose` with that token in env `GITHUB_TOKEN`, and revokes it (existing revoke step). Commit author and committer are the App bot `<app slug>[bot] <<bot user id>+<app slug>[bot]@users.noreply.github.com>`; `propose` reads the bot user id with `GET /users/<slug>[bot]` and adds the matching `Signed-off-by` trailer (DCO). The PR opens normally, so `pull_request` runs of `formula-check.yml` and of the tap's own CI start and satisfy the required checks; auto-merge (squash) merges.
- `dispatch_checks` and every check dispatch from `propose` are removed (t21, t23, e2, t20, tj4, docs). `formula-check.yml` triggers: `pull_request` only (plus nothing else).
- T20's experiment now measures the App flow on velnor-lab: App-opened PR, `pull_request` checks start without approval and attach to the head, required checks satisfied, auto-merge merges, CODEOWNERS (R12) does not block a formula-only PR and does block a PR that touches `.github/`.

## R12 (owner, 2026-11-29): CODEOWNERS protects the verifier and the config
Each tap gets `CODEOWNERS` listing the owner (written in issue text inside a code span: `@donbeave`) for `/.github/`, `/.velnor/`, `/CODEOWNERS`, `/scripts/`, `/mise.toml`, `/mise.lock` and, where present, `/lib/`. No owner for `/Formula/`. protect-main's pull_request rule: `required_approving_review_count: 0`, `require_code_owner_review: true`, squash only, linear history, required checks `Formula checks` (from GitHub Actions) and `DCO` (plus the jackin tap's existing `Required`), bypass: repository admin role with `bypass_mode: "pull_request"` only (so the owner can merge his own PR that touches owned paths). `homebrew verify` keeps refusing a PR that changes a formula together with `.velnor/` or `.github/`.

## R13 Preview pruning never deletes a release a formula still needs
With a tap, `prune-previews` keeps: the newest `keep` previews; every tag referenced by any `Formula/*.rb` of the tap default branch whose `[[formula]]` has this repo as `source` and `channel = "preview"` (inventory read from the tap's `.velnor/homebrew.toml` on its default branch, not from the notify list); every tag referenced by the head of any open PR from a `velnor/formula/*` branch; and every preview younger than 24 hours. Applies to t41, t42, t43, t44, e4, i1, jackin oj2/tj2/tj3.

## R14 No signing anywhere; unsigned x86_64 is valid
Remove every remaining mention of `sign-macos`, `rcodesign`, `codesign --force` and Intel signing as a requirement (t13, t14, t15, t25, t28, t28v, t28p, t29, t32, t33, t51, t52, t53, t53v, e1, e3, e5, i1, jackin). Every macOS check accepts an unsigned x86_64 binary and verifies a signature when present; arm64 must be signed.

## R15 Step output names cannot collide with formula names
`homebrew verify` writes per-formula outputs as `formula-<name>=changed`; the fixed outputs `tap` and `tap_dir` keep their names. Conditions use `steps.verify.outputs['formula-<name>']`.

## R16 Rule 14 evidence for zigbuild, and a pre-tag lab trial
The Docker experiments of 2026-11-28 (breakdown.md) are the experiment that decided zigbuild. Add E1 task `t15q` per A-t28's round-2 Fix: a Linux-only attested tag-push release on `tailrocks/velnor-lab` from the t12 candidate, tag `lab-zigbuild-linux-v0.0.0`, before t28; o15 extends its owner-only tag rule and environment allowlist to `lab-zigbuild-linux-v*`; t28v is blocked by t15q. t15 stays the four-platform qualification after t28.

## R17 Linux runtime packages for formula tests
New optional `[[formula]]` key `linux_packages` in `.velnor/homebrew.toml` (t21): Ubuntu package names `[a-z0-9][a-z0-9.+-]*`, default `[]`. `formula-check.yml` (t24f) adds, after `Verify the formulas` and before any brew step, `sudo apt-get update` and `sudo apt-get install --yes --no-install-recommends <packages>` as two steps, only when some changed formula declares packages. jackin's two formulas declare `linux_packages = ["libsecret-1-0"]` (tj4). The rendered formula is unchanged.

## R18 jackin's stable sentinel stays until the first stable PR
Per B-ij's Fix: a jackin tap preparation (fold into tj4 if it stays ≤10 steps, else a new task tj4p before tj4) keeps `Formula/jackin.rb` as a standalone disabled `0.0.0` sentinel (no helper import, no capsule resources, its reciprocal `conflicts_with`), deletes the old preview, dev formula and `lib/jackin_formula_support.rb`; the first stable bot PR replaces the sentinel; the first preview PR passes strict audit with the sentinel present.

## R19 Mechanical findings
Rust file-size limits, exhaustive initializers, test registration, wrong line numbers, impossible Done-when boxes, task-flow mismatches (a PR task's boxes must be checkable before merge; post-merge checks go to an Owner task): apply as the Fix says.

# Resolutions after review round 3 (2026-11-29, final fix round before filing). Override earlier ones where they differ.
Round-3 reviews: plan-review/out3/A-<key>.md and B-<key>.md. Fix every verified **blocker**; fix a major when it is cheap and local; skip style.

## R20 A Task's Done-when is checkable before its PR exists
taskrock-issue opens the PR only after every Done-when box passes on the branch, and the manager merges. So no Done-when box may read PR state, CI on the PR, merge state or post-merge state. Such checks go into the last Step as "merge conditions for the manager", or into the Owner task that follows. Sweep every Task for this.

## R21 One Task = one branch = one PR in one repository
A Task that needs PRs in two repositories, or two PRs in one, is split into one Task per PR, chained with blocked_by. A cleanup PR that must merge later is its own Task.

## R22 Lab state is a chain
Each lab trial starts from the exact state the previous one leaves. Write the state handoff in each lab task: what the previous task leaves (workflows, rulesets, tags, locks, environment), what this task changes, what it leaves. A later trial never assumes the pre-trial state. Native macOS trials get their own tool locks (not the Linux-only zig locks) and run only the helper's macOS archive.

## R23 Pruning rule (final)
`prune-previews` deletes a preview only when all hold, checked again immediately before each delete: it is not among the newest `keep` (keep ≥ 1, so the newest preview is never deleted); it is older than 24 hours; no file under `Formula/` on the tap default branch references its tag; no file under `Formula/` in the head of any open PR of the tap (every file of each head, not only the branch-named one) references it. The tap only ever proposes the newest preview (t44 skips an older or already-served one), so a PR opened after the last read proposes a kept preview. State this argument once in t41 and reference it elsewhere.

## R24 The jackin stable sentinel is replaceable
An existing formula that is `disable!`d at version `0.0.0` with no release URL of the formula's source is a sentinel: `update`, `verify` and `propose` treat it as absent (no downgrade refusal, no URL parse), and the first stable PR replaces it. Define the rule once in t22 (`Existing::Sentinel`), use it in t22v, t23 and t44, and in jackin tj4p/tj4/ej2.

## R25 A failed experiment still closes with evidence
An experiment Task records `Verdict: FAIL` evidence in its PR and closes; the downstream gate checks for `Verdict: PASS` in the recorded file, so a FAIL keeps the dependent work blocked; the manager then files an Owner task with the evidence. A discovery timeout is recorded as FAIL with the reason.

## R26 Mechanical
File-size and module-registration limits, lint rules, compile paths, golden and sample recording: apply the Fix.
