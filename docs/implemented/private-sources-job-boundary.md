# The private-sources job boundary

## Decision: the private-sources App key

The App private key that `[private_sources]` names in `private_key` is
referenced only by one generated job, `private-sources`, which runs no
repository code. Every job that compiles receives its own fetched sources
from that job as a sealed artifact and never references `private_key`.

### The `private-sources` job

- One job per generated workflow that has a job which fetches private
  sources: `ci.yml`, `release.yml` and `image.yml`. It has `needs: plan`, plus `needs: gate` in `release.yml`: it does not wait for the compiling jobs through `needs`,
  because it waits for their public keys (see "The seal").
- `environment: { name: <environment>, deployment: false }`, where
  `<environment>` is the new required key `[private_sources].environment`, with
  `signing_public_key`, accepted from helper 0.1.125; the sealed hand-off
  requires helper 0.1.126. Without these keys, the table keeps the per-job
  token below that helper version.
  The `private_key` and `sources_signing_key` secrets are environment secrets
  of that environment, and no other job references either.
  `deployment: false` creates no deployment record. See "Environment
  requirements" in [the compiling job boundary](private-sources-compile-boundary.md).
- Trigger gate: the trust condition of the jobs it feeds, and a non-empty
  recipient set:
  the event, fork and bot checks of the plan job, plus `needs: gate` and
  `FROM_A_PUSH` in `release.yml` (`workflow_run`), so a fork's CI completion
  never runs it against fork-controlled manifests. It does not copy a job's
  path filter or matrix `if:`: the plan output says which jobs run, and
  `private-sources` seals only to those. Its `if:` also requires that the plan
  selects at least one compiling job that needs private sources, so a run with
  no Rust changes mints no token and fetches nothing.
- `runs-on` is the fixed GitHub-hosted label `ubuntu-26.04` in `ci.yml`,
  `release.yml` and `image.yml`, independent of `fork_runner` (a GitHub
  Enterprise Server host cannot be detected at generation, so the hand-off is
  for github.com hosted runners), so it
  needs no fork fence and never shares a pool with a self-hosted pool of the
  compiling jobs: a consumer that holds the only slot of a pool while it waits
  for its copy would keep the producer from starting. A repository whose
  compiling jobs run on the same hosted label shares that account's hosted
  concurrency (see "Remaining same-job gaps"). Generation refuses the
  hand-off when `rust-ci.toml` declares that label self-hosted, see
  "Preconditions". The one-job shape is not used
  with this hand-off: the workflow always has a plan job. Permissions: `contents: read`, `pull-requests: read` and
  `actions: read`.
- Steps, in order: checkout with `persist-credentials: false`; the helper
  setup; `velnor-ci private-token-allowed` on `merge_group`; the
  privacy-gated restore of the Sources cache, which today is one entry shared
  by every root (`velnor-src-<os>-<arch>-all.roots-<locks>`), with today's key,
  restore keys and privacy condition. Then, for each compiling job the plan
  selects (see "One bundle per job"): that job's own `velnor-ci app-token`
  step, then `velnor-ci sources stage --job-key <job key>`, which copies the
  restored `registry/index`, `registry/cache`, `registry/src` and `git/db`
  into `$RUNNER_TEMP/velnor-sources/<job key>` when the job has a Sources
  restore, and uses `--empty` when it does not,
  then that job's own `velnor-ci app-token` and `velnor-ci fetch` steps,
  rendered as today's steps of that job, with the same `if:` on the plan's
  `*_mode` outputs, and run with `CARGO_HOME` set to its stage directory.
  They fetch what that job fetches today: its roots, a grouped job's members as
  today's fetch names them (only the members the run selects off the default
  branch, every member on it), and every root for the job that saves the
  Sources cache on a run that saves it, as today's second fetch does. Each
  fetch revokes its own token, as today. The token and fetch steps carry
  `private_steps::unless_hit` over the restore: on an exact hit they mint no
  token and download nothing, and the compiling job's own Sources restore
  supplies the sources. The stage runs by selection: it needs only that the
  plan selects the job, and it exists only for a job with a Sources restore or
  a private fetch, so an asset-only job gets no Cargo trees. The fetch runs
  only when the job's token step produced a token
  (`steps.private-token-<job key>.outputs.token != ''`): a fetch without a
  token would run checkout code (a `build.rustc-wrapper` of
  `.cargo/config.toml`) in a job that holds both keys, so a job whose token was
  withheld gets the stage of the restore and nothing fetched. The cache saves
  of the compiling jobs stay where they are. For `[[release_assets]]` it keeps
  the privacy step and, per asset, today's privacy-gated cache restore (key
  `release-asset-<sha256>`), `release-assets-check`, a second `velnor-ci
  app-token` and `velnor-ci fetch-assets` (step `release-assets-fetch`, which
  runs when every asset hit or a token exists), and the cache save when the
  restore missed, which needs a successful `release-assets-fetch` and runs only
  on a push, schedule or manual run on the default branch (the job then has
  `cache-mode: write`, see decision 5 of `docs/proposed/cache-decisions.md`),
  with `release_asset_steps::token`'s skip: an exact hit for every
  asset mints no token and makes no request, and `fetch-assets` still hashes the
  restored file again. `seal` checks each asset's SHA-256 once more before it
  seals. Then `velnor-ci sources seal`, which reads each job's public key
  from the jobs API, seals that job's bundle to it and uploads the copy. There
  is no `jdx/mise-action`, no cargo wrapper and no `[[test_setup]]` step. The
  fetches use the toolchain of the runner image, as they do today.
- The token steps keep their conditions: no token for a fork pull request, a
  pull request opened or pushed by a bot, or a merge queue entry that
  `private-token-allowed` did not allow. On a trusted event where the token is
  withheld, for example a merge queue entry that `private-token-allowed` did
  not allow, and with no cache hit, the job seals an empty bundle to each
  selected job's key, and the compiling jobs take the tokenless path. On a fork
  or bot pull request the gate skips the job and no bundle exists.

Asset restore precedence: the open bundle wins. `private-sources` keeps the
privacy-gated asset cache restore and save; only the consumers drop asset
caching, so `velnor-ci sources open` is the only source of the asset files in
a compiling job, and it checks their SHA-256 again.

### One bundle per job

A job's bundle holds nothing that the job does not hold today. A compiling
job mints its own token, fetches only its own roots and revokes the token
before it builds. A job with a Sources restore holds the privacy-gated
restore, one entry shared by every root and restored by exact key or by its
restore-key prefix, plus what its own fetch adds. Its bundle is its stage
directory: when the job has a Sources restore, a copy of that restore under
the same privacy condition plus the same fetch with the same arguments; when
it has no Sources restore, an empty stage plus only its own fetch output. It
also holds the release assets that the job declares, and no asset of another
job.

So a dependency's build script in job A reads job B's private sources only
where it can today: when both are in the shared Sources cache, which a private
repository restores into every compiling job with a Sources restore. In a
public repository, where no Sources cache holds private sources, and on a run
that restores nothing, A's bundle holds only what A's own fetch fetched.

The cost is one copy of the restored Sources for each selected job, and, on a
miss, one token and one fetch for each job, as today. On an exact hit no token
is minted.

### The seal

No standing secret reaches a compiling job. Each run exchanges keys, and the
sealed copies are signed, so a compiling job can trust only what
`private-sources` produced.

1. Each job that compiles and that the plan selects runs `velnor-ci sources
   keygen` as its first step after the helper setup and before any step that
   runs repository code. It generates an X25519 key pair, keeps the private key
   in the memory of one background helper process or, where that is not
   possible, in a file under `$RUNNER_TEMP` with mode 0600, and writes only
   the public key, as 43 base64url characters, to its step output `public`
   (step id `velnor_key`). The next step publishes the key in its own name:
   `name: 'velnor-key ${{ steps.velnor_key.outputs.public }}'`, `run: 'true'`,
   with the same `if:`. The runner of that job evaluates the name and
   reports it to the jobs API, and no other job can write a step of this job,
   so the name binds the key to the job. No key artifact exists.
2. `private-sources` takes the selected jobs from the plan output and reads
   each job's public key from the jobs API of the run attempt (`actions:
   read`): the job whose name is the one the generator rendered for that job
   key, and in it the one completed, successful step whose name is
   `velnor-key`, a space and a key. A key counts only from such a step.
   The matrix key must be part of the rendered job name, or two jobs of one
   matrix would share a name and fail that check; generation refuses a matrix
   job whose name omits it.
   Two jobs of that name in the attempt, no such step or more than one, or a
   value that is not a valid X25519 public key, fails that job's copy, and
   nothing is sealed to it. The deadline is per job, from the jobs API: while
   a selected job is queued, `private-sources` keeps waiting, up to that job's
   `timeout-minutes` (rendered by the generator next to the job key); once the
   job runs, it gives the job 15 minutes from its `started_at` to publish its key.
   A job that is still queued at its `timeout-minutes` is treated as lost.
   Polls back off exponentially with jitter, from 5 seconds doubling to a 60
   second ceiling. The first step of the job reads `GET /rate_limit` and fails
   fast, naming the cause, when the remaining budget cannot cover the expected
   waits (see "Request count"). It seals and uploads each
   copy as soon as its key arrives, not after all keys have arrived. A consumer
   that is waiting therefore never holds a runner that the producer needs for a
   key that has not arrived yet. A key still missing at that job's deadline fails only
   that job's copy: the others are already uploaded, and `private-sources` then
   fails with the missing job names. A job that the plan does not select is not expected. A selected job that the
   jobs API reports as skipped, cancelled or completed without a key stops being
   waited for at once, so it cannot hold the others up.
3. `velnor-ci sources seal --into <dir>` writes, for each key, a tar of
   that job's stage directory, `git/db`, `registry/index`, `registry/cache`
   and `registry/src` under `$RUNNER_TEMP/velnor-sources/<job key>` (an
   offline fetch needs the index cache entries to resolve crates), and the
   release-asset files that job declares, encrypted in 64 KiB chunks with
   the `ring` crate. The producer makes an ephemeral X25519 key pair and
   computes a shared secret with the job's public key (a low-order point is
   refused). HKDF-SHA256 takes that shared secret as input keying material, the
   ephemeral public key followed by the job's public key as salt, and
   `velnor-private-sources-v1`, a space and `seal` as info. It yields a 32-byte
   AES-256-GCM key and a 7-byte nonce prefix. Each 12-byte nonce is that
   prefix, a 4-byte big-endian chunk counter that starts at 0, and one final
   byte that is 1 for the last chunk only, so a truncated file does not
   decrypt. The authenticated data of every chunk is the header
   `VELNOR-SEAL-2` and a newline, then the ephemeral public key. The sealed
   file is that header, the ephemeral public key and the chunks. The producer
   signs the ciphertext with Ed25519, using `sources_signing_key`, over a
   domain tag (`velnor-private-sources-v1`) and the fields job key (the job id
   and matrix key as one value), run id, run attempt and the raw 32-byte
   SHA-256 of the ciphertext. Each field is a 4-byte big-endian length, then
   the bytes (the run id and attempt as decimal text), so no two tuples encode
   alike. It uploads the copy and the signature as
   `velnor-sources-<job id>[-<matrix key>]-<run_attempt>` with
   `retention-days: 1`. Each job's plaintext holds only what that job holds
   today (see "One bundle per job"). On a trusted event where the token is
   withheld and nothing was fetched it seals an empty bundle.
4. A compiling job polls for its own copy, with the same backoff, for at most 15
   minutes, and downloads it. It stops waiting as soon as the jobs API shows
   `private-sources` finished without its copy, which it checks on every 4th
   poll. The download is a zip of two files, untrusted until the signature
   verifies, so preflight and archive indexing together read at most 256 KiB
   from it, and a zip with more than two entries is refused before the
   signature is looked at. `velnor-ci sources
   open --from <dir>` then verifies the signature against the public key pinned in
   `.velnor/rust-ci.toml` (`[private_sources].signing_public_key`) and the
   job's own id, matrix key, run id and attempt. A bad or missing signature
   fails the step before anything is decrypted or extracted. It then decrypts
   with the job's private key and extracts only regular files and directories to
   relative paths under `$CARGO_HOME/git/db`, `$CARGO_HOME/registry/index`,
   `registry/cache`, `registry/src` and under the declared
   `<dest>/<asset>` of each release asset. A link, an absolute path, a `..`
   part or a changed byte fails the step and extracts nothing. It checks the
   SHA-256 of each asset again. An empty bundle means the tokenless path.

The signing key lives only in `private-sources`, whose memory repository code
never reaches. Repository code in job A can upload a forged copy under job B's
name before `private-sources` does, but B rejects it: the signature does not
verify, so B fails closed instead of building from forged sources.
Repository code in job A can also read the run's `ACTIONS_RUNTIME_TOKEN` and
write or delete artifacts under any name, but it cannot write a step name of
job B, so it cannot have B's copy sealed to its own key. Repository
code can read its own job's private key and decrypt its own copy, which it
already holds in plaintext, and cannot decrypt another job's copy or another
run's. Nothing secret travels through a job output or an expression.

Request count. Backoff from 5 seconds doubling to 60 seconds gives about 17
polls in 15 minutes. A compiling job issues about 17 list requests plus one
download. `private-sources` issues about 17 polls of at most two requests
each (the jobs API, a second page for a run of more than 100 jobs). A run with N expected jobs therefore costs at most about 34 + 18 N
requests against the 1000 per hour per repository of the run token, and a
typical wait of under a minute costs about 4 requests per job. The first step of
`private-sources` reads `GET /rate_limit` and fails fast, naming the cause,
when the remaining budget is below that figure for the jobs the plan selected,
before it mints any token. There is no fixed cap on jobs.

Cost of a long-lived producer. Because the deadline follows each job's queue
time, `private-sources` can stay alive for up to the longest
`timeout-minutes` of a selected job plus 15 minutes, for example on a
serialized pool. It holds one hosted runner for that time, which counts against
the account's hosted concurrency and bills its minutes, and it polls about once
a minute at the backoff ceiling, at most two requests per poll. The budget check
prices that worst case: 2 requests per minute of the longest deadline, plus 18
per selected job.

Re-runs. A re-run of a compiling job generates a new key pair, and the copy
sealed in the earlier attempt is not sealed to it. The re-run therefore needs
`private-sources` to run again. A compiling job that re-runs alone times out
after 15 minutes with the message "re-run all jobs: private-sources must run
again to seal to this job's new key". The same holds after the artifacts'
retention expires.


[The compiling jobs and preconditions](private-sources-compile-boundary.md).
