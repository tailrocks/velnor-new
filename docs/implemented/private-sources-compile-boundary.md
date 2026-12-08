# The private-sources compiling job boundary

[The private-sources job and seal](private-sources-job-boundary.md).

### The jobs that compile

Each job that fetches private sources today keeps the check and loses the token and fetch
steps and gains no `needs: private-sources`. After the checkout and the helper
setup, and before every step that runs checkout code, it runs `velnor-ci
sources keygen` and the step that names its public key, then the
privacy-gated Sources restore, then `velnor-ci sources open`, then `velnor-ci fetch --anonymous`. The restore is today's
`actions/cache/restore` step with id `sources_<slug>` (`gate::sources_step`),
with today's keys and privacy condition; the `actions/cache/save` of the same
job keeps reading `steps.sources_<slug>.outputs.cache-hit`, and
`VELNOR_SOURCES_RESTORED` reads the same step. On a hit the restored registry
leaves nothing to download, and `fetch --anonymous` finds it all offline.

The `keygen`, `velnor-key`, `open` and `fetch --anonymous` steps carry the
same trust condition as the `private-sources` gate: the event, fork and bot
checks, named exactly: the head repository is this repository, and `github.actor` and
`github.event.pull_request.user.login` both do not end in `[bot]` (and `needs: gate` and `FROM_A_PUSH` in `release.yml`), rendered from
one shared expression. When the condition is false, `private-sources` is
skipped, no copy will exist, and the job must not wait for one: it skips those
steps and takes today's tokenless path: the privacy-gated restores, then
`velnor-ci fetch --anonymous` (`cargo fetch --locked --offline`), which can
still succeed for a root with no private dependency. `fetch --anonymous` carries
no trust condition of its own, because it makes no request and refuses a token.
The gate also
needs the job to be in the recipient set, which a running consumer always is,
because it is selected by the plan, so no separate recipient-set term is added
to the consumer condition.

The privacy-gated Sources restore carries `private=true` and
`token_allowed(private-check)` (`repository_conditions` adds it to every
cache restore). It passes on a push, a schedule, a manual run and a
`workflow_run`; on a same-repository pull request whose `github.actor` and
pull request user login both do not end in `[bot]`; and on a merge queue entry
only when `private-token-allowed` allowed it. It skips a fork pull request, a
bot's pull request and a refused merge queue entry. A compiling job therefore
keeps the `private-token-allowed` step on `merge_group` (it creates no token
and reads only `GITHUB_TOKEN`), because the restore's condition reads it. That
step is the one workflow-`GITHUB_TOKEN` step left in a compiling job. Its
environment is `GITHUB_TOKEN`, `VELNOR_API_URL` and
`VELNOR_MERGE_GROUP_HEAD_REF`, it calls `GET /repos/{repo}/pulls/<number>` and
the queue-entry lookups of `velnor-ci private-token-allowed`, and it runs
before any repository code. The
tokenless fallback is one sequence everywhere in this document: the
privacy-gated restores, then `cargo fetch --locked --offline`. On a fork pull
request, a bot's pull request and a refused merge queue entry the restores are
skipped, so when `private_base_caches` is enabled nothing private is restored
and the job builds only what the non-private caches provide, offline. Without
`private_base_caches`, the restore may use the shared base caches. A root with no private dependency
succeeds only when those caches hold every crate.

Token skip. Each token is skipped only when everything it covers hit. The
sources token is skipped (`private_steps::unless_hit`) only when every cached
root hit; one missing root mints it. The asset token is skipped only when every
asset hit (`release_asset_steps` `any_miss`); one missing asset mints it. The
two tokens are independent.

The fetch runs `cargo fetch --locked --offline` with the guarded
environment of today's fetch and no token: registry crates come from the opened
registry `index`, `cache` and `src` (or the restored Sources), and git sources come from
the opened `git/db`, so a consumer downloads nothing again. A crate or private
git dependency that the bundle and the restore both lack fails closed. The
bundle is larger by the registry crates; it is still one artifact per job with
1 day of retention. The fetch is not "no
repository code": cargo reads the checkout's manifests, and `fetch_home.rs`
vets `.cargo/config.toml` (and the other cargo config files) before cargo
runs. Every later cargo command runs offline, as today. When the bundle is
empty (a trusted event where the token was withheld), the job takes today's
tokenless path: the restores, then `cargo fetch --locked --offline`.

No job other than `private-sources` references `private_key` or
`sources_signing_key`, and no compiling job references any secret for this
hand-off. The release App key is not covered
by this decision.

### Environment requirements

- The `private_key` secret is an environment secret, which a private
  repository on the GitHub Free plan cannot use. Generation cannot see the
  plan, so `doctor` checks it and the `velnor-ci app-token` step fails with a
  message that names the cause when the secret is missing.
- `sources_signing_key` is an Ed25519 private key, an environment secret of the
  same environment. Its public half is pinned in `.velnor/rust-ci.toml` as
  `[private_sources].signing_public_key`, and `doctor` checks that the two match
  where it can.
- The environment has no custom protection rules and no required reviewers: a
  job that waits for approval would hold `private-sources` past the compiling
  jobs' wait. Any deployment branch policy must admit the refs the workflow
  runs on, `refs/pull/*/merge` and `gh-readonly-queue/*` included.
- Delete any repository or organization secret named `private_key` or
  `sources_signing_key`: it would be
  reachable from every job that references it, outside the environment fence.
  `doctor` warns when it finds one.

### Preconditions

`private-sources` runs only on an ephemeral runner. Generation puts it on the
GitHub-hosted label `ubuntu-26.04` and refuses the hand-off when `rust-ci.toml`
declares that label self-hosted on `runner` or a test lane `runner`, or
`workflows.toml` declares it on a workflow runner, job runner, matrix runner
label or `scale_set_runner`, because a process an
earlier job left running could read the App key. It cannot see what a host maps
the label to: on a GitHub Enterprise Server host, or where an administrator
routes the label to a self-hosted pool without declaring it anywhere, the
precondition is not checked. It
also refuses `[private_sources]` together with a `trusted_runner`: remove that refusal only
with an issue that shows `private-sources` must run there. These shared-host
preconditions apply only to `private-sources`; the compiling jobs run on
whatever runners the workflow already uses.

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
  It can read only its own job's private key, which gives it only the copy it already holds.
- A key exchange per run leaves no standing secret: a leak in one run decrypts
  nothing of another run. A long-lived passphrase in the compiling jobs was
  ruled out for that reason.
- A re-run needs a new exchange (see "The seal"). That costs a re-run of
  `private-sources`, and in return no token or key outlives its run.
- `generator/CONFIG.md` forbids an artifact that holds private sources in a
  form that a reader of the repository can use, because anyone who can read
  the repository can download its artifacts. The sealed artifact holds them
  only encrypted, one signed copy to each job's per-run public key.
- `docs/goals.md` promise 4, "Secrets never reach the build", is met in
  full only when no long-lived secret is in the memory of a job that builds.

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
- Unsigned copies. Any job of the run can upload an artifact under another
  job's name, so a copy must prove it came from `private-sources`.
- A public-key artifact (`velnor-key-<job key>-<attempt>`) found by name.
  Repository code in a running job can upload under the name of a job that is
  still queued, with the run's `ACTIONS_RUNTIME_TOKEN`, and the producer would
  seal that job's copy to the uploader's key.
- That artifact bound by its `created_at` inside the job's keygen step window,
  and refused when the name was uploaded twice. The runtime token can delete
  an artifact of the run (as upload-artifact's `overwrite` does), so a
  sibling can replace the key just after it is uploaded, inside a step window
  that the jobs API reports to the second. The step name has no such race and
  needs no artifact.
- Uploading the key before anything else runs. A queued job uploads nothing
  while a sibling that already runs repository code waits for it.
- One bundle of the union of the selected roots for every job. In a public
  repository, and on a run that restores nothing, it gives job A private
  sources that today only job B fetches.
- A long-lived passphrase, as an environment secret, to derive the seal key.
  One exfiltration by repository code decrypts every later run's artifact
  until the secret is rotated.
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
- The compiling jobs wait for `private-sources` (or the reverse) past the 15
  minute bound often, for example on a busy self-hosted pool. Then raise the
  bound within the request budget, or seal per Cargo root.
- A run exhausts the 1000 requests per hour limit of the run token. Then poll
  less often or move the exchange to a different run-scoped channel.
- GitHub's artifact API lists a same-run artifact late. Then replace the poll
  with a cache or a different run-scoped channel.
- The jobs API does not report the evaluated `velnor-key` step name of a job
  that is still running, or truncates it, or a job's runner credentials can
  rename a step of another job. Check the first two on the first real run
  before #3535 merges. Check the third with a negative test on the same run:
  from job A, using its run token and every API the token reaches (the REST
  and GraphQL APIs, the artifact and cache services, and the runner's internal
  timeline and Results-service endpoints), try to write or rename a step of
  job B, and record each refusal. If one succeeds, the step name does not bind
  the key to the job, and the design is reopened. The `created_at` window is
  one candidate to weigh then, not the decision: it would bind a key artifact
  by `created_at` inside that job's successful keygen step window, download it
  by the id listed, and leave the delete-and-replace race inside that window as
  a residual gap.
- Copying the restored Sources once for each selected job makes
  `private-sources` measurably slower than today's slowest fetch. Then stage
  by hard links for the read-only parts, run the per-job fetches in parallel,
  or seal the restore once and send each job only its own fetch on top.

