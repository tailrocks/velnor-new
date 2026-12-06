# The job is the trust boundary

Repository code (a Cargo build script, a test, a task body) runs as the same
user as every later step of its job. It can write `GITHUB_ENV` and
`GITHUB_PATH` (for example `LD_PRELOAD`, `PERL5OPT`, `PERL5LIB`), replace a
file it owns between a checksum and an `exec`, and leave processes running.
Per-step hardening (`env -i`, copy-verify-exec) narrows this and cannot close
it. Only a job boundary does.

## Rule

A step whose result or credentials matter runs in a job where no repository
code has executed. That covers the verdict of a required check, any token, and
any cache publication. A job that runs repository code hands data to such a job
only as artifacts, which the receiving job validates.

## What velnor-gen enforces

`crates/velnor-gen/tests/it/job_trust_boundary.rs` reads every
generated workflow in `generator/samples/*/expected/` and fails when a step
that runs repository code, or follows a repository-code step in the same job,
carries a token or produces a verdict. A token is `GITHUB_TOKEN`, `GH_TOKEN`,
`github.token`, `ACTIONS_RUNTIME_TOKEN` or `secrets.`, in the step or in the
workflow or job `env` the step inherits. A verdict is `velnor-ci gate` or
`velnor-ci cache check` (as `"$VELNOR_EXEC" gate` and
`"$VELNOR_EXEC" cache check`), or `velnor-ci verify`. A step counts as
repository code when it runs `cargo`, `"$VELNOR_EXEC" run `, `mise run`, or a
local action.

## Where the generated workflows put the boundary

| Concern | Job |
|---|---|
| Required verdict | `required`, which runs no repository code |
| Upload verification, cache waste check (token) | `rust-trim` and `cache`, which run no repository code |
| Release tokens (GitHub App token, `contents: write`) | release jobs that run no repository code, fed by artifacts |

## A secret is held for the whole job

Step order does not protect a secret. The runner receives every secret that a
job references in the job message, before the first step, and the
`Runner.Worker` process keeps it in memory until the job ends. On a
GitHub-hosted runner the job user has passwordless `sudo` and is in the
`docker` group, so any step that runs repository code, before or after the
step that uses the secret, can read that memory as root. The
`tj-actions/changed-files` compromise (CVE-2025-30066) read secrets this way.

So the rule for a `secrets.` value is stricter than the rule for a token
output: a job that references a `secrets.` value runs no repository code at
any position.

## Decision: the private-sources App key

The App private key that `[private_sources]` names in `private_key` is
referenced only by one generated job, `private-sources`, which runs no
repository code. Every job that compiles receives the fetched sources from
that job as a sealed artifact and never references `private_key`.

### The `private-sources` job

- One job per generated workflow that has a job which fetches private
  sources: `ci.yml`, `release.yml` and `image.yml`. It needs no other job, so
  it runs in parallel with the plan job.
- `environment: { name: <environment>, deployment: false }`, where
  `<environment>` is the new required key `[private_sources].environment`.
  The `private_key` secret is an environment secret of that environment.
  `deployment: false` creates no deployment record. See "Environment
  requirements" below.
- Trigger gate: `private-sources` carries exactly the `if:` and the checkout
  ref of the jobs it feeds, including `needs: gate` and `FROM_A_PUSH` in
  `release.yml`. In `release.yml` (`workflow_run`) a fork's CI completion
  therefore never runs it with the key against fork-controlled manifests.
- `runs-on` is rendered as for the plan job of the same workflow, with the
  same fork fence. A non-ephemeral self-hosted runner is refused, see
  "Preconditions". Permissions: `contents: read` and `pull-requests: read`.
- Steps, in order: checkout with `persist-credentials: false`; the helper
  setup; `velnor-ci private-token-allowed` on `merge_group`; `velnor-ci
  app-token`; `velnor-ci fetch` with the token for every Cargo root of the
  workflow, which revokes the token as it does today; for `[[release_assets]]`
  the asset restore, a second `velnor-ci app-token` and `velnor-ci
  fetch-assets`, and the asset save; `velnor-ci sources seal`; and
  `actions/upload-artifact` of the sealed file as `velnor-private-sources`
  with `retention-days: 1`. There is no `jdx/mise-action`, no cargo wrapper
  and no `[[test_setup]]` step. The fetch uses the toolchain of the runner
  image, as it does today.
- The token steps keep their conditions: no token for a fork pull request, a
  pull request opened or pushed by a bot, or a merge queue entry that
  `private-token-allowed` did not allow. Then the job seals nothing.
- Outputs: `handoff` is `sealed` or `none`, and `attempt` is the `github.run_attempt` of the
  run that sealed. Neither is secret. No key is an output.

Asset restore precedence: the open bundle wins. The asset restores and saves
move into `private-sources` and are removed from the compiling jobs, so
`velnor-ci sources open` is the only source of the asset files there, and
it checks their SHA-256 again.

### The seal

`velnor-ci sources seal --into <dir>` writes a tar of `$CARGO_HOME/git/db`
and of the fetched release-asset files, encrypted with AES-256-GCM in the
STREAM construction of the `aead` crate (`aes-gcm`, 64 KiB chunks), under a
32-byte key derived with HKDF-SHA256 from the environment secret
`sources_passphrase` (input key material), with `github.run_id` and
`github.run_attempt` as the salt and info. The key is not written anywhere:
no job output, no expression, no file.

`sources_passphrase` is an environment secret of `[private_sources].environment`.
Only the compiling jobs and `private-sources` reference it; each passes it to
the `velnor-ci sources` step through `env` as `VELNOR_SOURCES_PASSPHRASE`.

`velnor-ci sources open --from <dir>` derives the same key from
`VELNOR_SOURCES_PASSPHRASE` in its own step environment, the run id and the
sealing attempt (`needs.private-sources.outputs.attempt`), decrypts, and extracts only regular
files and directories to relative paths under `$CARGO_HOME/git/db` and under
the declared `<dest>/<asset>` of each release asset. A link, an absolute
path, a `..` part, a wrong key or a changed byte fails the step and extracts
nothing. It checks the SHA-256 of each asset again.

Why the compiling jobs may hold the passphrase: repository code in those jobs
already holds the plaintext sources it builds, so the passphrase exposes
nothing new there. A reader of the repository who downloads the artifact does
not have the secret and cannot decrypt it. A passphrase from a job output or an
expression would appear in the step environment that the runner logs before any
mask applies, which is why no key travels that way.

Each run and attempt derives a different key, so a bundle from another run
does not open. A re-run of a failed compiling job has a new `github.run_attempt`
but re-uses the sealing attempt from the output, so it still opens the bundle.

### The jobs that compile

Each job that fetches private sources today gets `needs: private-sources` and
loses the check, token and fetch steps. After the checkout and the helper
setup, and before every step that runs checkout code, it downloads
`velnor-private-sources` and runs `velnor-ci sources open` when
`needs.private-sources.outputs.handoff == 'sealed'`, then `velnor-ci fetch
--anonymous`. That fetch runs `cargo fetch --locked` online with the guarded
environment of today's fetch and no token: crates.io sources come from the
network, and git sources come from the opened `git/db`. A private git
dependency that the bundle lacks fails closed. The fetch is not "no repository code": cargo reads the
checkout's manifests, and `fetch_home.rs` vets `.cargo/config.toml` (and the
other cargo config files) before cargo runs. Every later cargo command runs
offline, as today. When the hand-off is `none`, the job keeps today's
tokenless path: the restores, then `cargo fetch --locked --offline`.

A re-run after the artifact's retention expired (`retention-days: 1`) must run
the whole workflow again, not only the failed jobs, because `download-artifact`
finds nothing. The compiling job fails with that message when `handoff` is
`sealed` and the artifact is gone.

No job other than `private-sources` and the compiling jobs references
`sources_passphrase`, and only `private-sources` references `private_key`.

The release App key is not covered by this decision.

### Environment requirements

- A private repository on the GitHub Free plan cannot use environment
  secrets, so generation refuses `[private_sources]` there.
- The environment needs protection rules (for example required reviewers or a
  branch policy) combined with `deployment: false`.
- Delete any repository or organization secret with the same name
  (`private_key`, `sources_passphrase`): it would be reachable from every
  job that references it, outside the environment fence. `doctor` warns when
  it finds one.

### Preconditions

`private-sources` runs only on an ephemeral runner (GitHub-hosted, or a
self-hosted runner with `ephemeral = true`). Generation refuses a
non-ephemeral self-hosted runner for `private-sources`, because a process an
earlier job left running could read the passphrase.

### Why this design

- The secret, not the token, is the asset at risk. The token is read-only,
  limited to the listed repositories and revoked before repository code
  runs. The App key mints new tokens until someone rotates it.
- GitHub documents that environment secrets "are only available to workflow
  jobs that reference the environment". GitHub does not document whether a
  repository secret that one job references reaches another job of the same
  workflow, so the design does not rely on that.
- Each GitHub-hosted job runs on a fresh virtual machine, so repository code
  in a compiling job cannot reach the memory of the `private-sources` job.
  It can read `sources_passphrase`, which gives it only what it already has.
- A re-run of failed jobs keeps the artifact of the jobs it does not re-run.
  A handed-over token would be revoked or expired by then. The sealed sources
  and the key derived from the passphrase and the run id and attempt stay
  valid until the retention ends, so a re-run of a compiling job still works.
- `generator/CONFIG.md` forbids an artifact that holds private sources in a
  form that a reader of the repository can use, because anyone who can read
  the repository can download its artifacts. The sealed artifact holds them
  only encrypted, under a key that is never written out.
- `docs/goals.md` promise 4, "Secrets never reach the build", is met in
  full only when the key is not in the memory of a job that builds.

### Ruled out

- Dropping `sudo` after the fetch. Root is also reachable through the
  `docker` group, the release `build_setup` script needs `sudo`, and the secret is in memory
  from the start of the job. Removing every path to root on every runner
  image cannot be proven.
- Moving the token steps earlier in the job. The secret is in memory before
  the first step.
- Handing the minted token to the compiling job. GitHub drops a masked job
  output, a re-run of a failed job reuses a revoked token, and a queue wait
  over one hour expires it.
- A plain artifact or a cache for the hand-off. A reader of a public
  repository can download the artifact, and a fork pull request can restore a
  cache of the default branch.
- An OIDC broker or a remote token service. Each project would have to run a
  service or trust one that holds an App key for its organization. Velnor is
  a generator and a helper, not a service. The hand-off is still needed,
  because repository code could otherwise request the OIDC token itself.
- Deploy keys for each private repository. A leaked deploy key reads its
  repository until someone removes it, and it needs ssh, which the fetch
  refuses.

### Tripwires

- GitHub documents that every repository secret that a workflow references
  reaches each of its jobs, or that environment secrets reach jobs that do not
  name the environment. Then the job boundary is not a boundary, and an OIDC
  broker is the next design.
- The `private-sources` job makes the critical path of a run measurably
  longer than the plan job. Then seal per Cargo root, and let each compiling
  job wait only for the roots it builds.
- An artifact uploaded in an earlier attempt is not visible to a re-run of a
  compiling job. Then the re-run argument fails, and the seal must
  not rely on an artifact of an earlier attempt.

## Remaining same-job gaps

These steps follow repository code in the same job. The test does not flag
them, because the generated YAML carries no token marker for them, but the rule
is not met in full.

- Cache publication in the root jobs: `actions/cache/save` for the target and
  sources caches runs after the tests. A build script can tamper with the
  directory before the save. The trusted base cache is written by the `cache`
  job; the per-job saves are the gap.
- Runner-injected credentials: `actions/upload-artifact`, `actions/cache/save`
  and `actions/cache/restore` run as JavaScript actions that receive
  `ACTIONS_RUNTIME_TOKEN`. The generated lane jobs run them after Cargo, so a
  process left running by repository code can read that token from the action's
  environment. The token only reaches the run's artifact and cache services.
  Closing this needs the uploads to move into a job that runs no repository
  code.
- Helper calls after repository code: `velnor-ci inputs save`, `cache decide`
  and `report` run from the launcher copied before the tests. The launcher can
  be replaced between steps. These steps hold no token. A wrong `cache decide`
  can only make a save more or less likely, and the cache save above is the gap
  that matters.
- The private-sources App key: until the `private-sources` job exists, each
  job that compiles with `[private_sources]` references `private_key` and
  then runs repository code. The decision above closes this gap.
- The release App key: `release-pr` and `tag` reference
  `RELEASE_APP_PRIVATE_KEY` and then run `release-plz`. The rules that keep
  cargo from compiling in those jobs narrow this, and the whole-job rule for a
  secret is not met.
