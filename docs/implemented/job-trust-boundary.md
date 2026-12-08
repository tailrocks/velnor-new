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

release-plz runs with the release App token and key in the `release-pr` and
`tag` jobs. It reads the repository's `release-plz.toml` and manifests, and
runs `cargo metadata`, `cargo update --workspace`, `cargo package --list` and
`cargo publish`, so it runs no repository code only while
`velnor-ci release check-config` has refused, before the token exists, every
setting that lets release-plz build or run repository code. The
classification is the decision "the release App key in `release-pr` and
`tag`" below; the precondition is stated in
[repo-verification.md](ci-maintenance/repo-verification.md#everything-goes-through-mbx).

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
local action. A step that runs `release-plz` counts as repository code too,
wherever the program stands in the script: after an assignment, `env`,
`timeout` or `bash -c`, on any line of a multi-line `run`, or as a word of a
script the test cannot read. It stops counting only when an earlier step of the
same job runs `velnor-ci release check-config` with a file list that contains
the `--config` path of that release-plz command. A release-plz command without
`--config`, or with a path the refusal does not list, stays repository code.
So does one that runs after `cd`, `pushd` or `popd` in the same script, or in a
step, job or workflow with a `working-directory`, because its relative
`--config` path then names a file the refusal may not have read.

A job that holds `id-token: write` or `attestations: write` is also a token
marker: a declared job with these scopes runs on a GitHub-hosted runner, has no
`run` step, helper, service or container, and only `download-artifact` (with a
plain path) and `attest` steps, because any shell there could use the OIDC
request variables to mint a token that the attest step then signs an artifact
for. `velnor-gen` refuses a declared job that does not meet this, and the test
fails on a generated job that runs repository code with these scopes.

A second rule of the same test follows "A secret is held for the whole job":
it fails when any job of a generated sample workflow references a `secrets.`
value, in the job, in the job `env` or in the workflow `env`, and has a step
that runs repository code at any position, before or after the step that uses
the secret. It counts repository code as above, so a release-plz step that an
earlier step of the same job guards with `velnor-ci release check-config` is
not repository code. The rule matches `secrets.`, `secrets[` and
`toJSON(secrets)`. The listed exceptions below are checked against their guards and become
violations when those guards no longer hold.

The sample test runs the rule over every sample. A pin below helper 0.1.125,
the first helper with the private-sources hand-off, is the legacy path: a
`[private_sources]` table there still mints the App token inside each compiling
job, so the sample `image-ghcr` references the key in the jobs `rust` of
`ci.yml` and `image-cluster-svc-build` of `image.yml` and runs repository code
in them. The test lists those six (workflow, job, step) triples in
`LEGACY_PER_JOB_TOKEN`. It fails on any violation outside the list, and it
fails when a listed triple no longer occurs, so the list cannot go stale. The
list is removed when the samples' pin is bumped after the `tools-v0.1.125`
release.

## Decisions: guarded same-job exceptions

The owner accepted the following narrowly identified exceptions. The classifier
requires the listed guard as well as the exact sample, workflow, job and step;
a listed violation that disappears is stale and fails the test.

- Qualification jobs in `qualification.yml` are accepted only when the
  workflow triggers solely on `workflow_dispatch` and the job permissions are
  at most `contents: read`. The current listed jobs also grant `actions` or
  `id-token` permissions, so this guard fails closed until that conflict is
  resolved. [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532551438).
- The `Check tag immutability rulesets` step in `tag-ruleset-drift.yml` is
  accepted only when the job requires the default-branch ref and that step is
  the sole token holder in the job. [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532551438).
- The `Record the tools save` step in `ci.yml` is accepted only when its
  condition requires the default-branch ref and a `push`, `schedule` or
  `workflow_dispatch` event. [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532916737).

## Where the generated workflows put the boundary

| Concern | Job |
|---|---|
| Required verdict | `required`, which runs no repository code |
| Upload verification, cache waste check (token) | `rust-trim` and `cache`, which run no repository code |
| Release tokens (GitHub App token, `contents: write`) | release jobs that run no repository code, fed by artifacts; the `release-pr` and `tag` jobs run release-plz only after `velnor-ci release check-config`, which makes it no repository code (see the decision on the release App key) |

## Release build jobs never load the repository's mise config

The release `build-*` jobs and the `family-versions` job (with mbx) check out
the repository and build it, and `family-versions` feeds the jobs that hold the
release App token. mise loads its configuration while it reads any file it
finds, so a template in `[vars]`, a `path:` tool or idiomatic version file, an
`asdf:` or `vfox:` plugin backend, a lock URL from any origin and a config file
named in another case (`Mise.toml` on macOS) can each run code or change `PATH`
in a job that uses `jdx/mise-action` with the repository's config. Checking each
route in the generator does not close the next one, so these jobs do not read
the config at all.

- `jdx/mise-action` only installs the mise executable (`install`, `cache`,
  `env`, `export_path` and `add_shims_to_path` are `false`, `sha256` pins the
  binary) and runs in `${{ runner.temp }}`, a directory with no configuration.
- The jobs set `MISE_NO_CONFIG`, `MISE_NO_ENV` and `MISE_NO_HOOKS` to `1` in
  their job `env`. With mbx, `cargo` is a mise command wrapper that reads only
  those variables and ignores the command-line flags, so without them it loads
  the checkout's `mise.toml` when the build runs `cargo`.
- The tools are requests that velnor-gen renders from the exact versions
  `mise.toml` pins: `rust` (with `mr_boxington=true` when mbx is on),
  `mr-boxington` and, for a zigbuild target, `zig` and `cargo-zigbuild`. They
  are installed with `mise -C "$RUNNER_TEMP/mise-release" --no-env --no-hooks
  install --locked` from a config and a lock that velnor-gen writes there. The
  lock holds only the row of each pinned version for the runner's platform,
  taken from `mise.lock` when its `url` is the canonical origin of the tool and
  its `checksum` a `sha256:` digest; velnor-gen writes the backend and every
  other field itself. Every other `mise` command is `mise --no-config
  --no-env --no-hooks exec`, and `rustup`, `cargo` and `rustc` run inside it.
- `release_isolation` in `velnor-render` selects the jobs by what they do (a
  checkout or the release App token), not by name. It fails rendering when
  such a job uses mise and lacks the three variables, has a `jdx/mise-action`
  step that is not set up that way, or runs a `mise` command without the three
  flags (the one install step above excepted).
- `release_mise_isolation.rs` renders a release with each hostile config above
  and checks every mise step and the job `env`; `release_mise_shim.rs` runs the
  rendered `mise exec ... -- cargo` step through a stand-in command wrapper and
  shows that a planted config is loaded when the job `env` is missing and not
  with it. The refusals of `.miserc.toml` files, of every wrapper except the
  exact mbx cargo wrapper, and of config names in any case stay as defence in
  depth.

Every step of these jobs loses the repository's mise tools, not only the build:
a `build_setup` script runs without the tools that only `mise.toml` declares.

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

The App key and the sealed hand-off are described in [the private-sources job
boundary](private-sources-job-boundary.md) and [the compiling job boundary](private-sources-compile-boundary.md).

## Decision: the release App key in `release-pr` and `tag`

The `release-pr` and `tag` jobs reference `RELEASE_APP_PRIVATE_KEY` and run
release-plz. They stay one job each, and the key stays in them. This is a
classification, not an exception: while the refusals below hold, release-plz
runs no repository code, so the rule "a job that references a secret runs no
repository code" is met. Repository code is any program whose bytes come from
the checkout or from a dependency: a build script, a proc macro, a test, a mise
task, a cargo wrapper, credential provider or alias, a changelog template
function (`get_env`) and a `replace_command`.

The secret-job rule of `job_trust_boundary.rs` enforces the classification in
the generated YAML: a release-plz step counts as repository code unless the
config refusal runs first, as "What velnor-gen enforces" says, in every job
that references a secret. The reviewed-version list and the refusals listed
below (#3547) enforce the rest. The decision holds only once both have landed;
until the version check lands it describes the target for that part.

### Why

- The checkout is the verified default-branch commit. Both jobs run only for
  `workflow_run.event == 'push'` on the default branch, so no pull request,
  fork or merge-queue code reaches them, and first-party code could already edit
  the workflow file they run from. What is left is dependency code, which runs
  only in a build, and these jobs build nothing. The private-sources build jobs
  differ on both counts: they run on pull requests and they compile.
- release-plz 0.4.3 starts only `cargo metadata`, `cargo update --workspace`,
  `cargo package --list`, `cargo locate-project`, `cargo info`, `cargo publish`,
  `cargo-semver-checks` and `git` (read from its source, `release_plz_core`:
  `cargo.rs`, `package_compare.rs`, `semver_check.rs`, `command/release.rs`).
  `check-config` refuses `semver_check` other than `false`, and refuses a
  crates.io publish without `publish_no_verify = true`, so `cargo publish` gets
  `--no-verify`. None of the rest compiles or runs a build script.
- `check-config` runs before the token exists and refuses every setting that
  names a program: external commands, `rustc-wrapper`, credential providers,
  `include` and any key off the allowlist. It also refuses a `.cargo/config` or
  `.cargo/config.toml` anywhere in the checkout, and a symlinked `.cargo`
  directory at any depth, not only on the ancestors of the release root, because
  release-plz runs `cargo package --list` in each member directory.
- The release-plz jobs pin the reviewed Rust toolchain, 1.100.0, instead of
  `stable`, and
  the step `env` sets `RUSTUP_TOOLCHAIN` to it and clears the compiler wrappers,
  so `rust-toolchain.toml` and a wrapper in the checkout are not read. The jobs
  use no mise.
- No workflow that holds the App key is rendered below helper 0.1.114: generation
  refuses it, so `actions/create-github-app-token` never receives the key in
  `with:`. From 0.1.114 the key reaches only the environment of the
  `velnor-ci app-token` step.
- The key is already an environment secret of `release`: in every generated
  sample, each job that references it names an `environment`.

The claim is about the reviewed tuple: release-plz 0.4.3 with Rust 1.100.0 (cargo
1.100.0), the versions that were read and run. A version can start
another program, so `velnor-release` refuses a release-plz version outside the
reviewed list. A version joins the list after every `Command::new` and
`run_cargo` call of its source, and every in-process path below, is shown to be
one of the commands above or refused by `check-config`.

In-process paths of 0.4.3. They run inside the release-plz process, so they
are not in the spawn list, and each reaches a child process only through a
setting that `check-config` refuses:

- release-plz links the `cargo` library and runs it in its own process
  (`GlobalContext`, `SourceConfigMap`). Cargo's registry and credential-provider
  resolution reads the cargo configuration there. The refusals of credential
  providers, registry redirects and every cargo config file cover it.
- release-plz links `git-cliff-core`, which runs `sh -c` for a changelog
  postprocessor. It is reached only through `replace_command` and
  `changelog_config`, which `check-config` refuses.

### Ruled out

- Mint the token in a keyless job and hand it to the release-plz job. GitHub
  redacts a masked output ("Outputs containing secrets are redacted on the
  runner and not sent to GitHub Actions"); a re-run of the failed job keeps the
  earlier attempt's output ("Jobs that aren't included keep their outputs from
  the previous attempt"), which holds a revoked token; and the token reaches
  release-plz anyway, so only the key would move. The sealed exchange of
  private-sources fixes the redaction, and adds a job, a wait and a key
  exchange to every release for a job that runs no repository code.
- Run release-plz with `GITHUB_TOKEN` and do the App writes later. The
  `release-tags` ruleset lets only the App create a tag, and an event made by
  `GITHUB_TOKEN` "will not create a new workflow run", so a release pull request
  gets no required checks. The later job would reimplement release-plz's push,
  pull request, tag and release in a key-holding helper, a larger surface than
  the one it removes.

### Tripwires

- A release-plz or cargo version, or a config route, that runs checkout or
  dependency code: drop the version from the reviewed list, or close the route,
  and if a second route is found, move the writes to the split in the second
  option.
- `release-pr` or `tag` runs for a pull request, fork or merge-queue event:
  the first reason fails. Mint in a keyless job and seal the token as
  private-sources does.

## Remaining same-job gaps

These steps follow repository code in the same job. The test does not flag
them, because the generated YAML carries no token marker for them, but the rule
is not met in full.

- Cache publication in the root jobs: `actions/cache/save` for the target and
  sources caches runs after the tests. A build script can tamper with the
  directory before the save. The trusted base cache is written by the `cache`
  job; the per-job saves are the gap.
- Hosted concurrency is a per-account limit, not a per-job one. The producer's
  hosted runner can queue behind the compiling jobs when the account is at its
  limit. The compiling jobs then wait out their 15 minutes and fail, and the
  run is re-run. Separate capacity is a request, not a guarantee.
- A signed poisoned cache hit: on a warm hit `private-sources` seals the cached
  sources and signs them. A Sources entry that repository code saved in an
  earlier run (see the cache publication gap above) is therefore signed, and
  every consumer trusts it. The signature proves the copy came from
  `private-sources`, not that its bytes are clean. The restore is exact-key and
  privacy-gated, as today.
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
- release-plz with the release App token in `release-pr` and `tag`: the
  classification of the release App key decision treats it as no repository
  code, and that holds only while `check-config` refuses
  `semver_check` other than `false`, a crates.io publish without
  `publish_no_verify = true`, every `release-plz.toml` key outside the
  allowlist (so no `[changelog]` `header` or `body`, `pr_name`, `pr_body`,
  `git_release_name`, `git_release_body`, `repo_url` or path settings), and
  every `replace_command` and `changelog_config`. The test checks the order and
  the file list in the generated YAML, not the content of the config; the
  content is checked at run time, in the same job, before the token is created.
  Three more conditions hold it. `velnor-release` refuses a release-plz version
  outside `REVIEWED_RELEASE_PLZ_VERSIONS`; a version joins the list after every
  program its source starts is shown to be one of `cargo metadata`,
  `cargo update`, `cargo package --list`, `cargo locate-project`, `cargo info`,
  `cargo publish`, `cargo-semver-checks` and `git`, or to be refused by
  `check-config`. `check-config` applies its cargo config refusals to every
  `.cargo/config` and `.cargo/config.toml` of the checkout and refuses a
  symbolic link named `.cargo` at any depth, because release-plz runs
  `cargo package --list` in each member directory. The jobs install the Rust
  toolchain `1.100.0`, not `stable`, and generation refuses a helper below
  0.1.114 for a workflow that holds the release App key. Cargo credential
  providers and git-cliff changelog postprocessors (`sh -c`) are child
  processes that release-plz would start in its own process, and `check-config`
  refuses both.
- `check-config` reads the checkout of the verified commit. For a `git_only`
  package release-plz reads `.cargo/config` and `.cargo/config.toml` from the
  commit of the release tag instead, so a file there that differs from the
  checkout is not checked. Nothing runs from it today, because with
  `git_only` release-plz runs no `cargo publish` and no build; it is a known
  limit of `check-config`.
