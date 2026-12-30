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

`crates/velnor-gen/tests/it/job_trust_boundary.rs` checks every generated
workflow in `generator/samples/*/expected/`, and the repository's own workflows. The rule fails when a
step carries a token while it runs repository code or after such code has run in
the job. A step is repository code unless it is a recognised plumbing step (see "Plumbing shapes" below). A token includes `GITHUB_TOKEN`, `GH_TOKEN`,
`github.token`, `ACTIONS_RUNTIME_TOKEN`, `VELNOR_APP_TOKEN`, secret expressions, inherited
environment values and explicit credentials passed to a reusable workflow. A step that exports a
token or secret to every later step (`core.exportVariable`, `$GITHUB_ENV`) makes the job carry that token from
that step on, so repository code after the export is a violation. A step that is not plumbing and writes the job
environment or path (`core.exportVariable`, `GITHUB_ENV`, `GITHUB_PATH`, `github.env`, `github.path`) counts as exporting a
credential unless every write is a reviewed literal form with a reviewed non-credential name: it fails closed on
an enumeration of `process.env`, a computed name or value, an alias of `core` and any other script statement.
Token detection is one normaliser (`token_reference`): the text is lowercased and its whitespace
removed, so `GITHUB.TOKEN`, `github["token"]`, `github . token`, `toJSON(github)` and `github.*` are the same
reference everywhere, including the ruleset guard.
A credential also travels through outputs, and no output name decides that (see "Credentials between jobs").

The classifier fails closed: an unknown `run` command is repository code.
It recognizes only the generator's specific safe commands and their literal
arguments, including helper invocations, installer payloads and launcher,
release preparation, checksums and selected archive operations. An expression
or unexpected option value does not match a safe command. A custom shell or
an overridden launcher or helper variable makes a `run` step repository code.
So does an env that is not a map, or one that sets the launcher, a loader or a startup
variable. A job container also makes action steps repository code. Local actions, Docker
builds with any context and reusable workflow calls also run repository code, and a call to a
reusable workflow in a job that holds a write permission is a violation of the write rule below.
`jdx/mise-action` is repository code after a checkout unless it is isolated (see "The mise action").
A `services.*.image` or `container.image` is code that runs before the first step, so it is repository code unless
it is pinned by `@sha256:` digest, has no expression and equals a row of `images.txt` (see "Images and the release mint").

The generated `mbx-grant` job of `[cache] mbx_remote = "cluster"` is the one other
holder of `id-token: write`. A render rule, `IdTokenJobRunsOnlyTheGrant`, refuses any
generated job with that scope that has a step other than the setup action (with the
launcher steps it expands to) and the `velnor-ci mbx-grant` step. The job runs on a
GitHub-hosted runner, has `needs: []` and no checkout, and it and its `needs` entry in
the jobs that build exist only when a redeem step is inserted. The test has no
exception for it, because the job runs no repository code.

The redeem step of a job that builds holds no scope, no GitHub token and no secret:
its only input is the ticket, a non-secret job output. The server binds the ticket to
the run through the runner pod that presents it. The credential it returns is bound to
the run and to the namespace of the repository, and allows only cache requests; it
allows writes only for a push to the protected default branch. A run-bound cache
credential for the run's own scope is not a secret under rule 4 of `docs/goals.md`:
that rule classes cache writes by scope, and it forbids the private-dependency token,
a write `GITHUB_TOKEN` and checkout credentials.

### Plumbing shapes

A step is repository code unless its whole mapping is a known plumbing shape. A prefix, a name or a
matching command is never enough. A step is plumbing when both hold:

- its kind is known: a `run` that is one of the generator's exact emitted commands (a helper
  invocation, an installer payload, a release helper, a checksum or an exact `echo`), or a `uses`
  string, and never both and never neither;
- every part of the mapping is in the reviewed tables under `crates/velnor-gen/tests/data/job-trust/`.
  `families.txt` lists, for the full `uses` string or the first three words of the `run`, the exact
  set of keys the step may carry. `envs.txt`, `withs.txt` and `ifs.txt` list the allowed `env` pairs,
  `with` pairs (per action) and `if` conditions as text. `dirs.txt` lists the allowed
  `working-directory` values. `continue-on-error` must be `true` and `timeout-minutes` must be 30
  where present. `name` and `id` are labels and are not compared.

In the tables, a reference to a step, a needed job or a matrix value (`steps.<id>`, `needs.<id>`,
`matrix.<id>`) is written `{id}` and a run of digits `{n}`, so the same row covers every step name and
number. A value that already contains `{id}` or `{n}` is refused. Because a pinned `uses` is part of the
family, a helper or action pin bump needs new rows. The failure message of the shape tests prints the
missing rows. Actions that run code of their own, such as `actions/github-script`, are not plumbing
unless a row lists their exact shape. A Docker build is repository code whatever its context.

The tables were taken from the steps of the generated workflows that the previous classifier accepted,
so a generator change that adds a new plumbing step is reported until its rows are reviewed and added.
A forged verdict by an accepted helper is a separate bug, tracked in
[#3782](https://github.com/tailrocks/velnor-new/issues/3782), and not part of this rule.

### Trust data

The committed workflows are the trust data. Under the generator-owned store each sample's `expected/` is a
golden compared byte for byte by the golden tests, and the repository's own `.github/workflows` are checked
by `velnor-gen check`; there is no second copy. Every exception covers a whole job and matches a reviewed
shape: a JSON file under `tests/data/job-trust/shapes/` that holds every workflow key but `jobs` (name, triggers,
environment, defaults, permissions, concurrency), the job with all its steps in order, and every job it needs,
directly or through other jobs. There is no step-level exception: a step added, removed, moved or changed
anywhere in the job, or a change to the workflow header or a needed job, returns the job to the ordinary rules,
and an exception whose job no longer has a violation of its class is stale and fails. The exception table is
`job_trust_boundary_job_exceptions.rs`; one entry is `(workflow, job, class, reason, shape)` with the class
`token`, `write` or `secret`. The three copies of `tag-ruleset-drift.yml` share one shape file. The three
copies of `qualification.yml` share one shape file except `mbx-cache-write-hosted`, whose qualification
sample copy is recorded separately from the repository and `velnor-new` copies, which render the same helper
pin.
Tests only compare. `mise run job-shapes` rewrites the shape files from the committed workflows (an ignored
test, `write_the_job_shapes`); review its diff before committing. `velnor-gen bless` is the only writer of the
goldens: it needs `--root` to contain `generator/samples`, never searches
the ancestors of the directory, stages every file before it renames any of them, and refuses under `CI` or
`GITHUB_ACTIONS`. The behavioural proof is the planned `lint-test-clean-tree` job of `ci.yml` (and
`mise run test-clean-tree` locally): after the `velnor-gen` tests the working tree, ignored files included,
must be clean apart from `target`. The check runs every git call with `GIT_NO_REPLACE_OBJECTS=1` and also compares the
`refs/replace` refs, `info/grafts`, `shallow`, `objects/info/alternates` and the effective hooks directory (the one
`core.hooksPath` selects) with their state at the start.

### Threat model

The rule guards the generator's committed output against regressions that let
repository code run in a job holding a credential, a token or provenance
write. For `run` steps it fails closed: a command that is not one of the
generator's exact emitted commands is repository code. For `uses` steps the
rule does not verify what the action runs. An external action counts as
repository code only when its job or step overrides the execution context, as
described above. Local `./` actions and `docker/build-push-action` steps (in any
case) count as repository code. An `env` that is an expression instead of a map
is never a safe context. The regression tests reject these crafted forms:

- Differently cased forbidden Docker inputs: `image_exception_rejects_case_insensitive_forbidden_inputs`.
- Any single-field change to a generated publish job (one test per publish job): `any_single_field_change_to_the_plain_publish_job_refuses_the_exception` and four siblings.
- Docker endpoint environment at any scope: `docker_endpoint_environment_at_any_level_refuses_the_exception`; expression-valued `env`: `a_whole_map_env_expression_refuses_the_exception_and_is_unsafe_context`.
- Buildx setup and second build steps in any spelling: `a_setup_buildx_step_in_any_spelling_refuses_the_exception`, `a_second_build_push_step_in_any_spelling_refuses_the_exception`.
- Contexts, `file`, `sbom` and `provenance` values other than the generated ones: `build_inputs_other_than_the_generated_values_refuse_the_exception`.
- A changed `needs` producer: `a_changed_producer_job_refuses_the_publish_exception`; a workflow that is not committed: `a_workflow_without_a_committed_view_does_not_match`.
- Token spellings after repository code: `token_spellings_after_repository_code_are_a_violation`.
- Step or inherited working directories for the ruleset command: `ruleset_exception_rejects_working_directory_overrides`.
- `TAR_OPTIONS` at step, job or workflow scope: `tar_options_at_any_scope_make_generated_extraction_repository_code`.
- Docker URLs, paths and default contexts: `docker_contexts_including_urls_run_repository_code`.
- Computed secret indices without the signing-key fetch gate: `computed_secret_indices_require_the_signing_key_fetch_gate`.
- Credentials forwarded through the assets reusable workflow: `build_assets_exception_rejects_forwarded_credentials`.

The reviewed release-plz binary counts as repository code unless an earlier
step in the same job runs `velnor-ci release check-config` on the exact config
path that the release command reads. A missing config, an unknown executable,
a changed working directory or a wrapper that changes directory prevents this
classification. The refusal must precede the release step and must not be
skipped when the release step runs.

### Credentialed jobs

A job is credentialed when it references a secret, or its effective permissions (the job's own, else the
workflow's) hold any scope at `write` (`contents`, `packages`, `actions`, `id-token`, `attestations` and the
rest), are `write-all`, or are absent at both levels: the repository default for the workflow token is `write`
(the live setting is `default_workflow_permissions: write`), so a job without `permissions` holds it. A
credentialed job cannot run repository code, and a call to a reusable workflow, local or remote, counts as
repository code. This is the write rule (`no_job_that_holds_a_write_permission_runs_repository_code`); it
replaces the earlier `id-token` and `attestations` rule and the local-call rule, and it needs no list of
credential-bearing inputs, because the permission itself is the trigger: an action's default `token` input
and a persisted checkout token exist only in a job whose permissions already made it credentialed. A declared
provenance job also runs on a GitHub-hosted runner, has no shell, helper, service or container, and has only
`download-artifact` with a plain path and `attest` steps. Any shell there could use the OIDC request
variables to mint a token that an attest step signs.

### The environment of a credentialed job

In a credentialed job, and in a job that references a token (the workflow `env`, the job `env`, `services`
or `container`, or the `env`, `with` or `run` of any step), every job-level and workflow-level `env` entry
must be a row of `tests/data/job-trust/job_envs.txt`: one exact `NAME=value` per line, digits not collapsed
(`MISE_NO_CONFIG=0` is not `MISE_NO_CONFIG=1`), sorted, and every row is used. Any other entry is a
violation, `{job}: env NAME=value is not a reviewed credentialed-job env`, and a whole-map expression fails
closed. A blank value is not an entry, because an empty string carries nothing (`GH_TOKEN: ""` only removes a
token); `token_reference` also ignores blanks, so a workflow that blanks the token variables is not a token
holder. No exception exists for this scan (`no_credentialed_job_has_an_unreviewed_env`). It replaces the
eight-name denylist that the execution-context check used at job and workflow scope: a denylist cannot name
`SHELLOPTS`, `PS4`, `GIT_CONFIG_*`, `BASH_FUNC_*`, `LD_LIBRARY_PATH`, `GIT_EXEC_PATH`, `HOME` or
`MISE_CONFIG_DIR`, and an allowlist does not need to. A step's own `env` keeps the short denylist (`BASH_ENV`,
`ENV`, `LD_PRELOAD`, `DYLD_INSERT_LIBRARIES`, `NODE_OPTIONS`, `PATH`, `PERL5OPT`, `PERL5LIB`), because step
`env` is too varied for a table.

### The mise action

`jdx/mise-action` is repository code when an `actions/checkout` step precedes it in the job and it is not
isolated (the name is compared case-insensitively, as for `docker/build-push-action`). The same holds after any
step that can write a mise config into the workspace root: an artifact download or a cache restore whose `path`
is the root, `.config`, `.config/mise`, `.mise`, `mise`, `${{ github.workspace }}`, a path with `..`, or an
absolute path (no `path` is the root), and any `run` that is not an echo or an exact generated helper invocation
(an extraction, a copy). A download to a path under `${{ runner.temp }}/` or to another relative directory such as
`dist` does not count. Before any such step the workspace is empty and the step is plumbing. The action runs `mise ls --json --current` in its
working directory whatever `install` and `env` say (upstream `src/index.ts` at the pinned commit
`409a7858`), and mise executes the repository's `mise.toml` `exec()` templates and sourced scripts while it
reads the config. So `install: false` with `env: false` is not an isolation. The step reads nothing only when its
`working_directory` is `${{ runner.temp }}` or a path under it with no `..` segment, or its own `env` sets
`MISE_NO_CONFIG` to exactly `"1"`. The rule is a predicate in `job_trust_boundary_mise.rs`, not a family row,
because isolation is a disjunction over three places (a path prefix with a `..` rule, a step `env` value and
`with` inputs) that a row per spelling cannot state. The ignored test
`the_oracle_mise_runs_repository_config_only_where_the_predicate_says_it_reads_it` runs a real mise against a
repository config with an `exec()` and a sourced script and pins the list to observed behaviour: run it with
`VELNOR_ORACLE_MISE=<path to mise> cargo nextest run -p velnor-gen --run-ignored only -E 'test(the_oracle_mise)'`.

### Credentials between jobs

A job that runs repository code must not read an output that bears a credential, in any reference form and at any
scope. An output bears a credential when its expression references a secret or a token, a step that mints a
credential (a `run` containing `app-token`), a step that runs repository code in a job that holds a credential
(a secret, a token, or a write permission, where absent `permissions` is write), or a bearing output of another job.
The set is the least fixed point over the job graph, so an output re-exported by a relay job still bears. A call of a
reusable workflow in a holding job bears the outputs its callee declares from a bearing source (a local callee is
read to depth three); a remote or unreadable callee bears every output. Every reference form counts:
`needs.X.outputs.Y`, `needs['X'].outputs['Y']`, `toJSON(needs)`, `toJSON(needs.X.outputs)`, `needs.*`, and an index
computed at run time, which reads every output. It counts in job and step `env`, `with`, `if`, `run`, `services`
and `container`. `needs.X.result` and `steps.X.outcome` are not outputs. A step of a job reads a step output the same
way: an output of a step that mints a credential, or of a step the job does not have, is a token. The generated
report step (`. "$VELNOR_EXEC" report`) reads the whole `steps` context for cache outcomes
(`crates/velnor-ci/src/io/report.rs`) and that one reviewed value is not a read. The unit is the output, not the
job: `gate.ready: "true"` of a credentialed job is data. The first design flagged every consumer of a credentialed
job (about 212 consumer lines in the generated workflows, all data outputs) and was refined to this rule.

### Images and the release mint

The reviewed shapes of services are `images.txt` (one digest-pinned image per row). A `services.*.image` or
`container.image` that is not listed, is not pinned by digest, or contains an expression runs unreviewed code in the
job before its first step: the token and secret scans report it, the write scan reports it, whatever the steps are.

The release App mint (`velnor-ci app-token --permission=contents:write`, and any use of `RELEASE_APP_PRIVATE_KEY`) is
valid only in `.github/workflows/release.yml` at a job id of `release_mints.txt` (a sample `release.yml` is the
same file name). In another file or job it is an unreviewed mint, which is repository code that holds the key. A scan
of text with no file name never satisfies the binding.

### Script digests

The shape of an excepted job also holds the SHA-256 of every shell script its `run` steps name (`bash qualification/mbx-cache-roundtrip.sh`),
read from the repository root; a missing file or a path built at run time never matches. Editing a script withdraws the
exception of the job that runs it until `mise run job-shapes` records the new digest in a reviewed change. The mbx
cache jobs of `qualification.yml` set `CARGO_HOME` and `MISE_CARGO_HOME` under `runner.temp` through the pinned
`cargo-home` step of that script (the generator does not allow `runner.temp` in a job `env`), so a repository
`.cargo` folder cannot be the Cargo home. Cargo still reads `$GITHUB_WORKSPACE/.cargo/config.toml` in that job. That
residual is covered only by the `workflow_dispatch` trigger of those jobs.

### Residual: the gate certifies a same-repository change to itself

The scans run from the pull request's own checkout, so a same-repository pull request that edits these tests, the
tables or the shapes is judged by the edited copy. Only a required owner review of `.github/`, `mise.toml` and
`scripts/` closes it, and that is an owner-only ruleset setting, tracked in
[#3770](https://github.com/tailrocks/velnor-new/issues/3770). No base-owned copy of the trust tests is built here.

### What the scans cover

Every `*.yml` and `*.yaml` directly in `.github/workflows`, whatever its first line says, and every golden. A
file that cannot be read or parsed fails the scan, and a directory or a symbolic link there fails it too. A
string that opens an expression (`${{`) and names `secrets` once whitespace is removed and the case folded is a
secret reference, and so is a string with an unterminated `${{`; the text is not parsed, so a `}}` inside a string
literal cannot hide the name. The whole `github` context (`${{ github }}`, `format('{0}', github)`) is a token
reference like `toJSON(github)`. A recorded `release-plz` config refusal holds only until a step that may write
the workspace (a checkout, an artifact download, an extraction or any unknown step); only an echo and an exact
generated helper invocation leave it standing.

Out of scope, tracked in [#3792](https://github.com/tailrocks/velnor-new/issues/3792): the
`lint-test-clean-tree` job runs the `velnor-gen` tests only, so a test in another workspace crate that writes
into the source tree is not caught by it.

The whole-job rule fails when a job references a secret anywhere, including
container or service registry credentials, and runs repository code before or
after that reference. It recognizes `secrets.`, `secrets[` and
`toJSON(secrets)`, and applies inherited workflow environment values and
reusable-workflow secrets. A signing-key job's fetch must have its exact token
condition.

The token, write and secret rules accept only the whole-job exceptions below. Each rejects unlisted
violations and listed entries that no longer occur. There is no name-only list: the six `image-ghcr` rows of the
former `LEGACY_PER_JOB_TOKEN` are now the whole-job `secret` exceptions of Class 7.

## Decisions: guarded same-job exceptions

The classifier accepts only the listed sample, workflow and job, for the listed class, while the whole job
equals its reviewed shape. A listed violation that disappears is stale and fails the test.

- Class 1: legacy single-job image publish (`velnor-ci` `< 0.1.132`, before the
  split `-oci` + `-publish` pipeline tracked in
  [#3722](https://github.com/tailrocks/velnor-new/issues/3722)) is accepted only
  for `image-cluster-svc-publish` in `image-ghcr/image.yml` (`0.1.116`). The four
  `0.1.132` image samples (`image-plain`, `image-private-handoff`,
  `image-workspace`, and `cancel-superseded-push`) build OCI archives in an
  uncredentialed `-oci` job and push from a checkout-free `-publish` job, so
  they carry 0 `IMAGE_PUBLISH` exceptions. The exception holds only when
  the publish job, every job it reaches through `needs` (transitively) and the
  workflow's top-level keys equal, as YAML values, the reviewed shape file of that exception
  (`crates/velnor-gen/tests/data/job-trust/shapes/`). Key order and YAML style do
  not matter. Everything else does: array order, scalar type and text, `uses`
  case and ref, and `env` at every level. A missing or unreadable shape
  refuses the exception. A generator change that alters a publish job needs a visible
  edit of the shape file. Any difference
  returns the job to the ordinary rules, which report the listed secret violation.
  [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533436066).
- Class 2: the listed jobs in `qualification.yml` in the `qualification` and
  `velnor-new` samples and in the repository's own copy are accepted, as `token` jobs or `write` jobs (the
  `actions: write` and `id-token: write` jobs: `artifacts`, `cache`, `cancel-service`, `empty-cache`,
  `mbx-cache-write` and `oidc`), only while the whole job and the workflow header equal the shape, which pins
  `workflow_dispatch` as the workflow's only trigger and each job's permissions to its map:
  `oidc-hosted` and `oidc-scale-set` have `contents: read` and
  `id-token: write`; `cancel-service-hosted` and `cancel-service-scale-set`
  have `actions: write` and `contents: read`; `cancel-service-check`,
  `stable-sources-producer-linux`, `stable-sources-linux-warm` and
  `stable-sources-linux-cold` have `actions: read` and `contents: read`.
  [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612).
- Class 3: the `tag-ruleset-drift` job of `tag-ruleset-drift.yml` (`token` and `secret` classes) is accepted
  only while the whole job equals its shape. The shape pins that the job requires the default-branch ref,
  holds no write permission, and runs exactly `node scripts/tag-ruleset-drift.mjs` with no step-level
  condition and with only the generated repository and ruleset-token environment values, with no inherited
  workflow or job environment or working-directory override.
  [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532551438).
- Class 4: the `assets` job in the `declared-workflows` sample's
  `release-checks.yml` (`token` and `write` classes) is accepted only when its `uses` is a local reusable
  workflow path and the called workflow grants `id-token: write` and
  `attestations: write` only to its `attest` job. The caller has no secrets
  mapping and passes exactly the generated `dry_run` and `version` inputs.
  [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7533094612).
- Class 5: the `Record the tools save` step in `ci.yml` is accepted only
  when its exact condition requires an uncancelled run, a local save failure
  or a completed remote save, the default-branch ref, and a `push`, `schedule`
  or `workflow_dispatch` event. One accepted condition also requires a
  successful plan with `rust_root_mode != 'none'`. The step runs exactly
  `. "$VELNOR_EXEC" cache check --success "$CACHE_OK"`, with `CACHE_OK` set
  to the generated expression that checks the local and remote save outcomes.
  [Decision](https://github.com/tailrocks/velnor-new/issues/3591#issuecomment-7532916737).
- Class 6: the `write` exception of the legacy image publish job
  `image-cluster-svc-publish` in `image-ghcr/image.yml` (`0.1.116`), which holds
  `packages: write` to push the image and runs the pinned build-push step; the
  same shape as Class 1. The four `0.1.132` image samples carry 0
  `IMAGE_PUBLISH_WRITE` exceptions.
- Class 7: two whole-job `secret` exceptions, `image-ghcr/ci.yml` job `rust` and `image-ghcr/image.yml` job
  `image-cluster-svc-build`. Their `Install tools` step (`jdx/mise-action`, unisolated) must read the repository
  `mise.toml`, so it cannot be isolated and is repository code. The exception is accepted only because the
  App key cannot be reached from it, and the shape pins each link of that argument:
  1. The only reference to `secrets.VELNOR_DEPS_APP_PRIVATE_KEY` is the step-level `env` of the step
     `private-token` (`velnor-ci app-token`). No job or workflow `env` holds it, and step `env` is not inherited
     by a later step.
  2. `velnor-ci app-token` (`crates/velnor-ci/src/io/app_token.rs`) reads the key into a zeroizing buffer, mints
     an installation token, prints `::add-mask::` and writes only the token to `GITHUB_OUTPUT`; the key is not
     written anywhere.
  3. One step, `Fetch the dependencies, then drop the token`, consumes the token through
     `VELNOR_PRIVATE_TOKEN`. `velnor-ci fetch` revokes it with `DELETE /installation/token` before it exits
     (`crates/velnor-ci/src/io/fetch.rs`; the revocation also runs on a panic through `Drop`, and a failed
     revocation fails the step), and a failed step stops the job before `Install tools`, which has no
     `always()`.
  4. The mint step runs only when the fetch step runs: the conjuncts of the fetch step's `if` are a subset of
     the conjuncts of the mint step's `if`, so no run mints a token that is not revoked.
  5. The order is `private-token`, fetch, `Install tools`, and no step other than fetch names
     `steps.private-token.outputs`.
  Facts 2 and 3 are properties of `velnor-ci` pinned by its own tests (`revocation_tests.rs`). Facts 1, 4 and 5
  are the shape: moving the fetch step after `Install tools`, adding a later reader of the token output, dropping
  the fetch condition from the mint condition or adding a job-level secret changes the job and withdraws the
  exception (`the_secret_exceptions_withdraw_when_the_job_changes_in_a_way_that_could_expose_the_key`). A key
  that stays unreachable by this argument is why Class 7 exists and a wider rule does not.
- Class 8: four whole-job `token` exceptions for the generated image build jobs `image-cluster-svc-build`
  (`image-ghcr` and `image-private-handoff`), `image-plain-svc-build` and `image-multi-bin-svc-build`. After the
  unisolated `Install tools` step, which must read the repository config to build it, they run the second
  tip gate (`velnor-ci image gate --only=tip`) with the read-only job token. They hold no secret and no write
  permission (`contents: read`). The alternative, moving the second gate before `Install tools`, changes what
  the gate proves, because it must sit right before the compile.

## Where the generated workflows put the boundary

| Concern | Job |
|---|---|
| Required verdict | `required`, which runs no repository code |
| Upload verification, cache waste check (token) | `rust-trim` and `cache`, which run no repository code |
| Merge-group lookup (`skip_push_after_merge_group`, `actions: read`) | `rust-merge-group`, which has no checkout and runs no repository code |
| Release tokens (GitHub App token, `contents: write`) | release jobs that run no repository code, fed by artifacts; the `release-pr` and `tag` jobs run release-plz only after `velnor-ci release check-config`, which makes it no repository code (see the decision on the release App key) |

## The merge-group lookup is a job of its own

`skip_push_after_merge_group` makes a push to the default branch ask the GitHub
API whether the merge queue already passed the commit. The ask reads runs and
jobs of the repository, which takes `actions: read`, and that scope also lets a
step download run logs and artifact contents. In a private repository both can
hold sensitive output. GitHub grants a permission to the whole job, so a job
that checks the code out and holds `actions: read` gives that scope to every
test, build script and task of a same-repository pull request.

With the key on, `velnor-gen` therefore renders the ask as the job
`rust-merge-group`: no checkout, the helper installation and the
`velnor-ci merge-group-passed` step, `actions: read` and `contents: read`
(the helper compares the pushed commits through the API), and a job condition
that limits it to a push to the default branch. The plan job, or the single job
and every `[[lint]]` job of a one-job workflow, waits for it and carries its
`skip_push` answer; their conditions hold `!cancelled()`, because a skipped
lookup would otherwise skip them on every other event. It would also skip every
job after them, since GitHub skips a job without a status function when any job
before it in its chain of `needs` was skipped, so those jobs hold `!cancelled()`
and the `success` check of the jobs they wait for. `Required` keeps `always()`. A failed lookup answers
nothing, and nothing is skipped. The repository that opts in pays one small pod
on a push to the default branch; a repository that does not opt in renders no
lookup job and no extra pod.

A job that waits for the lookup through another job (a lane job behind the plan
job, a `[[lint]]` job, the private-sources producer) gets the same two additions
to its condition: `!cancelled()` and the `success` check of the jobs it waits for,
except the lookup. A job that already holds a status function keeps its own
condition.

`crates/velnor-gen/tests/it/merge_group_lookup.rs` renders the one-job,
lint-test and groups shapes with the key on and fails when a lane job that checks
the code out holds an `actions` permission, or when the lookup job checks the
code out or holds any other scope than `actions: read` and `contents: read`.
`merge_group_private_sources.rs` renders the same shapes with a private source
and fails when the producer is skipped on a pull request or a merge group.
Two jobs hold `actions: read` with a checkout and are not part of that claim:
`rust-budget` (push and schedule only, runs only the helper) and the producer
(see "Remaining same-job gaps"). Other keys that read the Actions API in a job
that runs repository code are listed there too.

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
  `signing_public_key`; the sealed hand-off requires helper 0.1.126. Without
  these keys, or below that helper version, the table keeps the per-job token.
  The `private_key` and `sources_signing_key` secrets are environment secrets
  of that environment, and no other job references either.
  `deployment: false` creates no deployment record. See "Environment
  requirements" below.
- Trigger gate: the trust condition of the jobs it feeds, and a non-empty
  recipient set:
  the event, fork and bot checks of the plan job, plus `needs: gate` and
  `FROM_A_PUSH` in `release.yml` (`workflow_run`), so a fork's CI completion
  never runs it against fork-controlled manifests. It does not copy a job's
  path filter or matrix `if:`: the plan output says which jobs run, and
  `private-sources` seals only to those. Its `if:` also requires that the plan
  selects at least one compiling job that needs private sources, so a run with
  no Rust changes mints no token and fetches nothing.
- `runs-on` is the GitHub-hosted label `ubuntu-26.04` in `ci.yml`,
  `release.yml` and `image.yml`, unless `[private_sources].runner` names
  another label (see "A self-hosted producer"). The label is independent of
  `fork_runner`: the job's `if:` already excludes a fork, so it needs no fork
  fence. A GitHub Enterprise Server host cannot be detected at generation, so
  the default is for github.com hosted runners. The default never shares a pool
  with a self-hosted pool of the compiling jobs: a consumer that holds the only slot of a pool while it waits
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
  restored `registry/index`, `registry/cache` and `git/db`
  into `$RUNNER_TEMP/velnor-sources/<job key>` when the job has a Sources
  restore, and uses `--empty` when it does not,
  then that job's own `velnor-ci app-token` and `velnor-ci fetch` steps,
  rendered as today's steps of that job, the token with the same `if:` on the
  plan's `*_mode` outputs and the fetch with the revoke `if:`, and run with `CARGO_HOME` set to its stage directory.
  They fetch what that job fetches today: its roots, a grouped job's members as
  today's fetch names them (only the members the run selects off the default
  branch, every member on it), and every root for the job that saves the
  Sources cache, on every run, in one fetch. That fetch is the only step that
  uses the token and revokes it, and it runs whenever the token exists. A
  `velnor-ci revoke-token` backstop step follows it. The token
  step carries `private_steps::unless_hit` over the restore: on an exact hit it
  mints no token and the fetch is skipped, and the compiling job's own Sources restore
  supplies the sources. The stage runs by selection: it needs only that the
  plan selects the job, and it exists only for a job with a Sources restore or
  a private fetch, so an asset-only job gets no Cargo trees. The fetch runs
  only when the job's token step produced a token
  (`steps.private-token-<job key>.outputs.token != ''`): a fetch without a
  token would run checkout code (a `build.rustc-wrapper` of
  `.cargo/config.toml`) in a job that holds both keys, so a job whose token was
  withheld gets the stage of the restore and nothing fetched. The cache saves
  of the compiling jobs stay where they are. Each cache save first rechecks
  `GITHUB_REPOSITORY` anonymously; only a 404 with GitHub's `Not Found` JSON
  message sets `not_public=true`, which permits the save. Redirects, other
  statuses and unreadable replies refuse it. The recheck's HTTP client does
  not follow redirects. For `[[release_assets]]` it keeps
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

The bundle leaves out the crates.io registry, which is public: the
`registry/index` and `registry/cache` directories named
`index.crates.io-<hash>`, `github.com-1ecc6299db9ec823` or
`github.com-25cdd57fae9f0462`. The job keeps the
crates.io directories already in its Cargo home and downloads what is missing
without a token. Cargo does not hash an archive it already has, so the producer
puts the SHA-256 of each crates.io archive it left out into the signed bundle,
and `open` deletes every crates.io archive of the job that the list does not
match, along with links, other entry types and non-ASCII names that could stand
in for one. The list proves an archive is the one the producer held, not that it
matches `Cargo.lock` (see "A signed poisoned cache hit"). The index is kept as it
is: a locked build checks what Cargo downloads against `Cargo.lock`.

So a dependency's build script in job A reads job B's private sources only
where it can today: when both are in the shared Sources cache, which a private
repository restores into every compiling job with a Sources restore. In a
public repository, where no Sources cache holds private sources, and on a run
that restores nothing, A's bundle holds only what A's own fetch fetched.

The cost is one copy of the non-public part of the restored Sources for each
selected job, and, on a miss, one token and one fetch for each job. On an exact
hit no token is minted. Staging clones each file (`FICLONE` on Linux,
`fclonefileat` on macOS) and copies it where the filesystem cannot clone; the
step prints both counts.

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
   `timeout-minutes` (rendered by the generator next to the job key), and from
   helper 0.1.144 for at least 120 minutes when the producer is GitHub-hosted
   or `private_sources.hold = true` (`--queue-wait-minutes 120`); a self-hosted
   producer without hold keeps only the job's `timeout-minutes`; once the
   job runs, it gives the job 15 minutes from its `started_at` to publish its key.
   A job that has no runner at the end of that wait is treated as lost.
   Polls back off exponentially with jitter, from 5 seconds doubling to a 60
   second ceiling. For the first 2 minutes of a wait, while `GET /rate_limit`
   shows at least 500 requests left, the seal and a compiling job poll after 1,
   2, 3, 4 and then every 5 seconds instead. The first step of the job reads `GET /rate_limit` and fails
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
   that job's stage directory, `git/db`, `registry/index` and `registry/cache`
   under `$RUNNER_TEMP/velnor-sources/<job key>` without the crates.io
   directories (cargo needs the index cache entries of a private registry to
   resolve its crates), and the release-asset files that job declares,
   compressed with zstd and then encrypted in 64 KiB chunks with the `ring`
   crate. The producer makes an ephemeral X25519 key pair and
   computes a shared secret with the job's public key (a low-order point is
   refused). HKDF-SHA256 takes that shared secret as input keying material, the
   ephemeral public key followed by the job's public key as salt, and
   `velnor-private-sources-v1`, a space and `seal` as info. It yields a 32-byte
   AES-256-GCM key and a 7-byte nonce prefix. Each 12-byte nonce is that
   prefix, a 4-byte big-endian chunk counter that starts at 0, and one final
   byte that is 1 for the last chunk only, so a truncated file does not
   decrypt. The authenticated data of every chunk is the header
   `VELNOR-SEAL-3` and a newline, then the ephemeral public key. The sealed
   file is that header, the ephemeral public key and the chunks. The producer
   signs the ciphertext with Ed25519, using `sources_signing_key`, over a
   domain tag (`velnor-private-sources-v1`) and the fields job key (the job id
   and matrix key as one value), run id, run attempt and the raw 32-byte
   SHA-256 of the ciphertext. Each field is a 4-byte big-endian length, then
   the bytes (the run id and attempt as decimal text), so no two tuples encode
   alike. It uploads the copy and the signature as
   `velnor-sources-<job id>[-<matrix key>]-<run_attempt>` with
   `retention-days: 1`, through the Artifacts v4 service. A runner gives
   `ACTIONS_RESULTS_URL` and `ACTIONS_RUNTIME_TOKEN` to actions and not to `run`
   steps, so an `actions/github-script` step right before the seal step exports
   both to it. Every step that fetches has run by then, and the job runs no
   repository code. Each job's plaintext holds only what that job holds
   today (see "One bundle per job"). On a trusted event where the token is
   withheld and nothing was fetched it seals an empty bundle.
4. A compiling job polls for its own copy, with the same backoff, for at most 15
   minutes, and downloads it. From helper 0.1.144 the 15 minutes start when the
   later of the two has started, `private-sources` or this step: a compiling job
   that got its runner long after `private-sources` still needs the time in which
   its new key is seen and its copy is sealed. While `private-sources` is queued,
   or not listed yet because the jobs it needs still run, the compiling job looks
   only at the jobs API, after 5 seconds and then at growing intervals up to 2
   minutes. A failed jobs listing does not end the wait. Once a listing has shown
   `private-sources` queued or not listed, failed listings are tried again up to
   the job's own `timeout-minutes`; before that, the 15 minutes go on. When they
   are over and no listing has worked, the step fails with that error. It stops waiting when the jobs API shows `private-sources` finished without its copy,
   which it checks on every 4th poll. The download is a zip of two files, untrusted until the signature
   verifies, so preflight and archive indexing together read at most 256 KiB
   from it, and a zip with more than two entries is refused before the
   signature is looked at. `velnor-ci sources
   open --from <dir>` then verifies the signature against the public key pinned in
   `.velnor/rust-ci.toml` (`[private_sources].signing_public_key`) and the
   job's own id, matrix key, run id and attempt. A bad or missing signature
   fails the step before anything is decrypted or extracted. It then decrypts
   with the job's private key and extracts only regular files and directories to
   relative paths under `$CARGO_HOME/git/db`, `$CARGO_HOME/registry/index`,
   `registry/cache` and under the declared
   `<dest>/<asset>` of each release asset. A link, an absolute path, a `..`
   part or a changed byte fails the step and extracts nothing. It checks the
   SHA-256 of each asset again. Before it installs anything it refuses a `registry` or `git` directory of
   `$CARGO_HOME` that is a link and deletes any restored `registry/src` and
   `git/checkouts`, which Cargo unpacks again from `registry/cache` and
   `git/db`. A tree that the bundle holds replaces the job's tree, except that
   the job's crates.io directories in `registry/index` and `registry/cache`
   stay. An empty bundle installs nothing and means the tokenless path; the
   derived trees and every unlisted crates.io archive are deleted all the
   same.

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

Request count. Backoff from 5 seconds doubling to 60 seconds, with a factor of
0.75 to 1, gives at most 23 polls in 15 minutes. The faster polls of the first
2 minutes are not part of this worst case: they are spent only while at least
500 requests remain, about 25 more per waiting job, so a run near the limit
polls at the slower pace. A typical wait of under a
minute costs few of them. While `private-sources` has no runner, `sources open`
lists the jobs at 5 seconds doubling to 2 minutes, at most 34 listings an hour
at jitter 0, each up to 2 requests. The first step of `private-sources` reads
`GET /rate_limit` before it mints any token. It fails, naming the cause, when
the requests that remain do not cover the worst case of the seal and of the
compiling jobs: 2 requests (the jobs API, a second page for a run of more than
100 jobs) for each poll of the longest deadline, counted for at most 60 minutes,
and 101 per selected job (up to 34 jobs listings at 2 requests each while
`private-sources` has no runner, one run attempt request for `sources open`,
one artifact listing per poll, a jobs listing on every 4th poll and the
download), plus two run attempt requests for the seal and the hold of
`private-sources`. So the generator sets no cap on jobs, but the budget
does. With all of the 1000 requests per hour and repository of the run token, a
run with a deadline of an hour or more can select 8 jobs, and fewer when other
runs have used requests. The later hold is not part of that limit: when only its
polls do not fit, the step warns and the run goes on.

Cost of a long-lived producer. Because the deadline follows each job's queue
time, `private-sources` waits for keys for up to the longest
`timeout-minutes` of a selected job plus 15 minutes, for example on a
serialized pool (its own timeout is described under "Re-runs"). From helper 0.1.144 the queue allowance is at least 120 minutes on a GitHub-hosted producer or one with `private_sources.hold = true`, so that limit is at least 135 there; a self-hosted producer without hold keeps the longest `timeout-minutes` plus 15, and a hold-enabled producer then also stays until the jobs that got
a copy have ended (see "Re-runs"). It holds one runner for that time (a hosted one by default,
which counts against the account's hosted concurrency and bills its minutes). At the backoff ceiling
it polls about once a minute, at most two requests per poll. In the hold it reads
`GET /rate_limit`, which costs no request, and keeps a reserve: what the budget
step asks for the required recipient jobs (those without `continue-on-error`)
plus 100, at least 400 and at most 600, while the budget step itself prices
every selected job, including optional ones. Below the reserve it polls
every 5 minutes, with 300 requests more than the reserve every 15 to 20 seconds,
and every minute between. Holds slow down but do not stop, so many of them at
once, or a much larger run beside them, can still find too few requests; the
budget step of that run then fails. While the API refuses every listing, a hold
waits until its limit. `Required` waits for `private-sources` too, so the hold adds the time to
its next poll to the critical path of a run: at most about 20 seconds with a full
budget, a minute with a used one, and 5 minutes when it is nearly spent.

Re-runs. A re-run of a compiling job generates a new key pair, and the copy
sealed in the earlier attempt is not sealed to it. The re-run therefore needs
`private-sources` to run again, and GitHub's "Re-run failed jobs" runs it again
only when it failed. From helper 0.1.144 the step after the seal, `velnor-ci
sources hold --recipients-env <name> --minutes <n> --until-job-minute <m>`, makes it fail when a job
that got a copy failed (it is absent when `private_sources.runner` is set—a
configured runner counts as self-hosted for this default even with a GitHub-hosted
label spelling—unless `private_sources.hold = true`, on `ubuntu-slim` and in `preview.yml`):

- It lists the jobs of the attempt again and again. `success`, `skipped`
  and `neutral` count as done. Any other conclusion fails the step at once; a
  completed job without a conclusion counts only when the next listing still has none. A
  job that is not listed yet and an API error are waited for. `hold` and `seal`
  read `GET /repos/{owner}/{repo}/actions/runs/{run_id}/attempts/{attempt}`
  once at startup when the attempt is above 1 and ignore job entries whose
  `started_at` is before its `run_started_at`, so a carried-over entry neither
  fails the hold nor gets a copy in the seal; with no metadata, or a failed
  request, no entry is treated as carried over. `sources open` keeps its
  existing check, made only after `private-sources` ended without a copy, not an
  unconditional startup fetch.
- The step holds no signing key, and its `ACTIONS_RUNTIME_TOKEN` is empty. The
  job still holds more than the step: the runner keeps the App key and the
  signing key in memory until the job ends, and the staged sources stay on its
  disk. The hold makes that time overlap with the repository code of the
  compiling jobs. On a GitHub-hosted runner no other job shares the machine; for
  a self-hosted one see "A self-hosted producer".
- A job with `continue-on-error` gets a copy but is not in the list of the hold,
  because its failure must not fail the run.
- The timeout of `private-sources` is `seal_minutes` (the longest recipient
  timeout, with its wait for earlier jobs, among all selected recipients, or
  120 minutes from helper 0.1.144 when that is longer and the producer is
  GitHub-hosted or `private_sources.hold = true`, plus 15 minutes for the
  key) without a hold. With a hold it is
  `max(seal_minutes, hold timeout)`, where `reserved = seal_minutes + 10` for
  the fetch and the uploads `+ 5` to spare, `--minutes` is the longest required
  recipient timeout limited to `360 - reserved` (0 when `reserved` reaches or
  exceeds 360), and the hold timeout is `min(reserved + --minutes, 360)`. So with a
  360-minute recipient the producer timeout is 375, the hold timeout is 360 and
  `--minutes` is 0; `--until-job-minute` is the hold timeout minus 5, at most
  355. `--minutes` is what is left after the longest possible seal, so the
  hold ends before the job timeout. A seal is usually short, so the hold goes on
  to `--until-job-minute`, 5 minutes before that timeout and counted from the
  start of the job. At that limit it passes with a warning that
  names the unfinished jobs.
- There is no hold when no time is left for one, as on `ubuntu-slim`, whose jobs
  end after 15 minutes. When the timeouts are so long that `reserved` reaches 345
  of the 360 minutes, `--minutes` is at most 15, the timeout is 360, and from
  `reserved` 360 on `--minutes` is 0 and only `--until-job-minute`, 355, counts.
  Until a listing shows when the job started, the hold then goes on for 4
  minutes. There is none in `preview.yml` either, because its attempt guard refuses
  a partial re-run.

In the new attempt the jobs API also lists the jobs that did not run again, with
their old steps and conclusions. `sources seal` and `sources hold` ignore those
entries, whose `started_at` is before the attempt's `run_started_at`; `sources
seal` makes no copy for a recipient with only carried-over entries in any
conclusion, and none for a job of this attempt that already ended with success
and a key.

"Re-run all jobs" is still needed in these cases: a recipient fails after the
limit of the hold, there is no hold, one job is re-run alone, a job with
`continue-on-error` is re-run without a failed required recipient, or the
artifacts' retention has expired. When the result of `private-sources` comes
from an earlier attempt, `sources open` fails at once, says that
`private-sources` did not run in this attempt, and names "Re-run all jobs". In
every other case without a copy it fails as soon as `private-sources` has ended,
and while `private-sources` has not ended it stops after 15 minutes, from
helper 0.1.144 not counting the time that `private-sources` waits for a runner,
with the message
"re-run all jobs: private-sources must run again to seal to this job's new key",
or with the listing error when no listing of the jobs has worked. From helper
0.1.144 a failed listing can delay each of these ends, because `sources open`
learns the state of `private-sources` only from a listing that worked.

### The jobs that compile

Each job that fetches private sources today keeps the check and loses the token and fetch
steps and gains no `needs: private-sources`. After the checkout and the helper
setup, and before every step that runs checkout code, it runs `velnor-ci
sources keygen` and the step that names its public key, then the
privacy-gated Sources restore, then `velnor-ci sources open`. When the repository declares a
Rust toolchain and the helper pin is 0.1.131 or later, the tools install
(`jdx/mise-action`) and the tools save follow, then
`rustup toolchain install <toolchain>` and `velnor-ci fetch --anonymous` with
`RUSTUP_TOOLCHAIN` set to it. They run after the tools install because the
`rustup` that installs the toolchain is the one the tools install puts on
`PATH`: a runner image keeps its own Rust off `PATH`. Without a declared
toolchain, or below 0.1.131, the fetch has no `RUSTUP_TOOLCHAIN` and no install
step, and it follows `sources open` before the tools install. The fetch holds
no token and no key, and the copy it reads is plaintext that the job's own
checkout code can read in any case, so running it after the tools install
exposes nothing the compile steps do not.

Which cargo the anonymous fetch runs. Without `RUSTUP_TOOLCHAIN`, the sealed
toolchain of the runner image when it has one, else the runner's rustup
default. With `RUSTUP_TOOLCHAIN`, the sealed toolchain only if the sealed cargo
has a sealed rustup and the sealed home holds a toolchain of exactly that name
or of `<name>-<host triple>`; otherwise the toolchain in the job's own rustup
home, the home the install step wrote. `Trusted::new` (`fetch.rs`) lists
`~/.local/share/mise`, `~/.cargo` and `~/.rustup` as tool directories, so
without a sealed toolchain the fetch can run a cargo that the checkout's mise
config installed. That adds no secret access, because the fetch holds no token
and no key; a fetch with a token never leaves the sealed toolchain. The restore is today's
`actions/cache/restore` step with id `sources_<slug>` (`gate::sources_step`),
with today's keys and privacy condition; the `actions/cache/save` of the same
job keeps reading `steps.sources_<slug>.outputs.cache-hit`, and
`VELNOR_SOURCES_RESTORED` reads the same step. On a hit the restored registry
leaves nothing to download.

The `keygen`, `velnor-key`, `open` and `fetch --anonymous` steps carry the
same trust condition as the `private-sources` gate: the event, fork and bot
checks, named exactly: the head repository is this repository, and `github.actor` and
`github.event.pull_request.user.login` both do not end in `[bot]` (and `needs: gate` and `FROM_A_PUSH` in `release.yml`), rendered from
one shared expression. When the condition is false, `private-sources` is
skipped, no copy will exist, and the job must not wait for one: it skips those
steps and takes today's tokenless path: the privacy-gated restores, then
`velnor-ci fetch --anonymous` (`cargo fetch --locked`, without a credential),
which can still succeed for a root with no private dependency. `fetch
--anonymous` carries no trust condition of its own, because it refuses a token
and runs with a Cargo home and a `HOME` that hold no credential, and it refuses
a registry token in any configuration file Cargo would read from the checkout or
its parents.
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
privacy-gated restores, then `velnor-ci fetch --anonymous`. On a fork pull
request, a bot's pull request and a refused merge queue entry the restores are
skipped, so when `private_base_caches` is enabled nothing private is restored
and the job has only what the non-private caches provide and what it can
download without a credential. Without `private_base_caches`, the restore may
use the shared base caches.

Token skip. Each token is skipped only when everything it covers hit. The
sources token is skipped (`private_steps::unless_hit`) only when every cached
root hit; one missing root mints it. The asset token is skipped only when every
asset hit (`release_asset_steps` `any_miss`); one missing asset mints it. The
two tokens are independent.

The fetch runs `cargo fetch --locked` with the guarded environment of the
token fetch and no token. Its `CARGO_HOME` is a fresh directory that links only
`registry/` and `git/` of the job's Cargo home, and its `HOME` is that
directory, so `credentials.toml`, `.netrc` and the global git configuration are
not read. Private sources come from the opened trees or the restored Sources;
cargo downloads nothing that they hold at the locked revision. A private
dependency that both lack fails closed, because no credential exists. Public
crates that both lack are downloaded and checked against the lock file. The
bundle is one artifact per job with 1 day of retention. The fetch is not "no
repository code": cargo reads the checkout's manifests, and `fetch_home.rs`
vets `.cargo/config.toml` (and the other cargo config files) before cargo
runs. Every later cargo command runs offline. When the bundle is
empty (a trusted event where the token was withheld), the job takes the
tokenless path: the restores, then `velnor-ci fetch --anonymous`.

No job other than `private-sources` references `private_key` or
`sources_signing_key`, and no compiling job references any secret for this
hand-off. The release App key is not covered
by this decision.

### Environment requirements

- The `private_key` secret is an environment secret, which a private
  repository on the GitHub Free plan cannot use. Generation cannot see the
  plan, and `velnor-ci` has no `doctor` command yet, so nothing checks the plan
  beforehand; `velnor-ci app-token` fails with a message that names the cause
  when the secret is missing.
- `sources_signing_key` is an Ed25519 private key, an environment secret of the
  same environment. Its public half is pinned in `.velnor/rust-ci.toml` as
  `[private_sources].signing_public_key`. `velnor-ci` has no `doctor` command
  yet, so nothing checks that the two match before a run; a mismatch fails when
  a compiling job opens its sealed copy.
- The environment has no custom protection rules and no required reviewers: a
  `private-sources` that waits for approval counts as queued, so the compiling
  jobs would wait for it up to their own `timeout-minutes`.
- The environment has a deployment branch and tag policy. Without one, a
  workflow on any branch can read both secrets. It admits the default branch,
  `refs/pull/*/merge`, and `gh-readonly-queue/*/*` when the repository has a
  merge queue. A wildcard does not match `/`, so `gh-readonly-queue/*` matches
  no queue entry. For a `tag_push` family release, the `release` environment
  admits the family tag pattern (for example `tools-v*`) as a tag rule, and
  `[private_sources].environment` needs the same tag rule when the tag push
  uses private sources.
- The environment exists, with its policy, before a workflow names it. GitHub
  creates a missing environment without any protection.
- Only trusted people can push a change to `.github/workflows/*`. A push
  ruleset restricts those paths on private and internal repositories; a public
  repository cannot use a push ruleset, so restrict write access to trusted
  maintainers and require review through branch rulesets. In a private
  repository, keep fork pull-request workflows from receiving secrets (turn
  off "Send secrets to workflows from pull requests" and leave "Run workflows
  from fork pull requests" off or require approval), so a fork pull request
  cannot add an environment job that reads the secrets. A `pull_request` run
  uses the workflow file of the pull request, so the branch policy does not
  stop a same-repository pull request that adds a job which reads the secrets.
- The GitHub App is installed only on the repositories that the projects
  fetch. The minted token is limited to `repositories`, but the key is not: it
  reads every repository of the installation.
- Delete any repository or organization secret named `private_key` or
  `sources_signing_key`: it would be
  reachable from every job that references it, outside the environment fence.
  `velnor-ci` has no `doctor` command yet, so it does not check for them.

### Preconditions

`private-sources` runs only on an ephemeral runner. Without
`[private_sources].runner`, generation puts it on the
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

### A self-hosted producer

A project that may not use GitHub-hosted runners names the producer's label in
`[private_sources].runner`, accepted from helper 0.1.129. The key changes only
`runs-on`: the job still runs no repository code, keeps its trust `if:` and
keeps its environment. Generation does not refuse a self-hosted label for it,
`ubuntu-26.04` included, because the key is the project's statement of two
preconditions that generation cannot check:

- Each runner of the label takes one job on a fresh runner and is destroyed
  after it. An earlier job then leaves no process, file or tool behind that
  could read the App key or replace `git` or `cargo`.
- A compiling job that waits for its copy cannot starve the producer's pool.
  Either the producer has a label of its own with room for one runner for each
  run in progress, or the shared pool is large enough for every waiting job and
  every producer. From helper 0.1.144 only the first form is accepted:
  generation refuses a self-hosted label that a job which opens a copy uses
  too. What `rust-ci.toml` and `workflows.toml` declare decides, not the
  spelling of the label; without a declaration only the exact label of a
  GitHub-hosted runner counts as hosted. Two labels of one pool are not visible to generation.
  When such jobs fill a shared pool, each holds a runner and waits for a
  job that cannot start, and no size of the pool rules that out for every load.

The risk that remains is that an ephemeral self-hosted runner is weaker
isolation than a fresh GitHub-hosted virtual machine:

- Runner pods of a scale set share the kernel of their node, and the node also
  runs jobs that execute repository code and dependency build scripts. A
  container escape, a privileged pod (Docker-in-Docker is one), a mounted
  container socket or a host path lets such a job read the App key and the
  signing key of a producer on the same node. Without a hold the producer ends
  after its last copy; a compiling job opens its copy before it runs repository
  code, so with one compiling job the two hardly overlap. With several
  recipients, one can run repository code while the producer waits for another
  queued job, up to that job's `timeout-minutes` (at least 120 minutes on a
  hosted producer; a configured self-hosted runner without hold keeps the
  recipient timeout). With a hold (helper 0.1.144; off by default when
  `private_sources.runner` is configured, even with a GitHub-hosted label
  spelling, unless `private_sources.hold = true`), the producer is alive for as
  long as the compiling jobs run and keeps the 120-minute queue floor, so
  enabling it means assuming that such a job can always meet a producer's keys
  on its node. A node pool that runs nothing but producers removes this;
  without one, the isolation between pods of one node is all that protects the
  keys.
- GitHub sends the job, with its secrets, to any runner that holds the label.
  Whoever can register such a runner for the repository receives the App key.
- The fresh runner is only as clean as its image and its volumes. A tool cache
  or work directory that survives the pod carries state from job to job and
  breaks the first precondition.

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
  A self-hosted producer gets this only as far as its pool isolates jobs.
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
- Workload federation for the GitHub App, which needs no key. A policy trusts
  one workflow file on one exact branch, and an App has at most 10 policies. A
  `pull_request` run has the ref `refs/pull/<number>/merge`, so no policy
  matches it.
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
- Workload federation for GitHub Apps accepts a ref pattern and more than 10
  policies. Then mint the token from the OIDC token and delete the App key.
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

## Decision: self-hosted runners only

`self_hosted_only = true` lets a private repository keep every generated job on
its own pool. It trades one boundary for others, and generation cannot check
any of them:

- The fence of a fork pull request moves from "never the pool" to "the pool when
  GitHub says the repository is private". In a public or internal repository
  the fork's jobs ask for a label that no runner holds, so they stay queued and
  the required check never passes. A skip was ruled out for those jobs: GitHub
  counts a skipped required job as passed. The exception is a job that calls a
  reusable workflow, which has no `runs-on`: its `if:` carries the fork test, so
  a pull request from a fork to a public or internal repository skips the call.
  The same fence also requires, for a `workflow_run` event, that the run's head
  repository is this repository, so a fork's pull request cannot reach the pool
  through a `workflow_run` workflow. Every fenced job and every call job carries
  that test, including the jobs of a workflow that a `workflow_run` workflow
  calls, because a called workflow sees the event of its caller.
- A pull request can edit its own workflow, so the boundary is the runner group
  (private repositories only) and the setting that keeps fork pull request
  workflows off in private repositories.
- By default, jobs that hold the release App key run on the pool that also runs
  repository code. `credential_runner` gives them another label; the
  private-sources keys and registry credentials have `[private_sources] runner`
  and `publish_runner`. Everything under "A self-hosted producer" applies to
  every self-hosted label that holds a credential.
- No label may be declared `hosted = true`: that declaration removes the fork
  test, and the generator cannot check that a custom label is GitHub's.

Jobs that sign an identity (`id-token: write`, `attestations: write`) stay
GitHub-hosted, and generation refuses them under the key.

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
- The generated `tag` step passes `--no-verify` itself, so the guard does not
  rest on the config alone: release-plz copies the flag into the default and
  every package config (`release_plz/src/args/release.rs:114`,
  `release_plz/src/config.rs:117-130`), and `cargo publish --no-verify` skips
  `verify::run_verify` (cargo 0.101.0, `ops/cargo_package/mod.rs:348`). The
  token-order check in `release_token_pin.rs` admits a step that runs while a token is
  alive only when it equals a reviewed shape of `steps.json`, field for field.
  The two release-plz steps are such shapes. Each carries the label of the
  `check-config` shape for its config, and the check refuses it unless a step
  with that label comes before it. For the `tag` step the reviewed value holds
  the `--no-verify` flag; the `release-pr` step has no such flag and rests on
  the `check-config` guard alone. A renderer mark does not admit a step.
- Every rendered step that runs repository code, repository config through
  cargo or mise, or a binary built from the repository is `Trust::Configured`:
  the smoke and `check-tag` steps, the `release_checks` commands, the cargo
  steps, the source fetch, the `velnor-gen` install from source, the tool
  installs (`jdx/mise-action` reads the repository's mise config), the
  `velnor-ci test-groups check` step (`cargo nextest list` runs build scripts)
  and `docker/build-push-action` (it builds the repository's Dockerfile).
  `RenderedStep::command` and `PinnedAction::step` take the trust as an
  argument, so no shared helper chooses it. `jdx/mr-boxington-action` is
  `Configured`: its post step runs `cargo metadata` without `--no-deps`, which
  runs the repository's `build.rustc` wrapper.
- The guard of the token order does not read shell and has no lexer of its
  own. A job is a secret job when it inherits every secret, holds a step that
  mints an App token, or reads a secret anywhere in the job or the workflow
  `env` (the reader is `velnor_workflows::reads_secret_in_value`, the one the
  job-authority check uses). A step mints by its identity, whatever its key
  source or the spelling of its binary: it runs `app-token` as the command's
  first argument or anywhere in a command the reader cannot follow (read by
  `velnor_workflows::invoked`), or it uses an action that is not on the
  reviewed list of actions that mint nothing (`actions/create-github-app-token`
  in any letter case is never on it). A mint that no shape names is refused,
  its shape must name the mint's own step `id` as its `token`, and the recorder
  refuses to record it. Every secret job must
  equal reviewed values, compared as parsed YAML:
  - Every step equals one complete step shape of
    `crates/velnor-gen/tests/token_shapes/steps.json`: `name`, `id`, `if`,
    `uses`, `with`, `run`, `shell`, `env`, `working-directory`,
    `continue-on-error` and `timeout-minutes`. Each shape lists the regions it
    may sit in: `plain` (a job that mints nothing), `before` the first mint,
    `window` (from a mint to the revoke step of its own token), `between` two
    windows, `after` the last revoke step, or `exported` (the step that writes
    `ACTIONS_RUNTIME_TOKEN` to the environment, and every step after it). A shape
    also lists the job shapes of `jobs.json` it was reviewed in, by name; a step
    that equals a shape reviewed only in other job shapes is refused. A shape that varies by sample or
    by helper version is one literal shape per value; no class, prefix or free
    argument exists. A shape may also name a role (`mint` or `revoke`) with the
    `token` it opens or closes, a label, and the labels of the shapes that must
    precede it.
  - A window ends at the revoke step of its token. That step is reviewed as a
    whole: it equals a shape with the role `revoke` and that token, its `if` is
    exactly `${{ always() && steps.<token>.outputs.token != '' }}`, its `run` is
    `velnor-ci revoke-token` (or the helper launcher form), its `continue-on-error`
    is true and its `env` holds the token only as
    `steps.<token>.outputs.token` of the same id, plus `github.api_url`. The
    generator renders it after every private-source fetch as a backstop, because
    the helper revokes on a signal too, and a cancelled job still runs it. It
    is rendered only for a helper that ships `revoke-token` (0.1.114); below it
    the fetch's own revoke is the only one and no guarded rendering pins that
    low. A helper older than the release that treats an already revoked token
    as done shows the backstop step as failed (the step tolerates it) when the
    fetch revoked the token first. The
    fetch that drops a token keeps the same `if` but is not a revoke; the same fetch
    without a token is a separate step for the runs that mint none. A step
    that revokes a token no mint of its job created is refused, as are two
    mints of one token and any action inside a window. It does not end at the last step
    that names the token, so repository code that runs after the revoke step
    sits in `after`, and a shape reviewed for `after` only is refused anywhere
    between a mint and its revoke step. A mint without a revoke step after it
    is refused.
  - A step that names a guard label runs after a step with that label and the same
    `if`, and every step between them is a reviewed non-writing step (a helper
    `app-token` or `release preflight`); any other step, a `git` run or an
    action, is refused.
  - The job, apart from its steps, equals one entry of `jobs.json` with the same
    `mints` flag as the job, so `env`,
    `if`, `outputs`, `permissions`, `container`, `services`, `secrets`,
    `defaults`, `runs-on` and `needs` are reviewed values. The workflow `env`,
    `defaults` and `permissions` equal one entry of `workflows.json`.
    `ACTIONS_RUNTIME_TOKEN` in the job or workflow `env` is refused, and the
    recorder never records such a scope.
  - A change to a secret job that the renderer makes fails the guard. The
    failure names the job, the step, the field and the nearest reviewed value,
    and says to review the new shape and add it to the file. The three files
    are what the test `the_reviewed_shape_files_are_exactly_what_every_rendering_records`
    records from every rendering: it fails on a shape or a region that nothing
    renders, and `mise run token-shapes` (an ignored test, `write_the_token_shape_files`) rewrites the files for review. A new mint
    never gets its role from the recorder, and the recorder refuses it; a person
    adds it. A new revoke gets its role only when the whole step is the reviewed
    revoke of a token its job mints; a step that names `revoke-token` and is not
    that step is refused.
- `check-metadata` (`cargo metadata --no-deps --offline`) stays `Generated`: it
  compiles nothing and runs no rustc wrapper. `velnor-ci inputs audit` runs
  `cargo metadata` with dependencies after the revoke, so it holds no token;
  running it with `--no-deps --offline` is a follow-up.
- `check-config` runs before the token exists and refuses every setting that
  names a program: external commands, `rustc-wrapper`, credential providers,
  `include` and any key off the allowlist. It also refuses a `.cargo/config` or
  `.cargo/config.toml` anywhere in the checkout, and a symlinked `.cargo`
  directory at any depth, not only on the ancestors of the release root, because
  release-plz runs `cargo package --list` in each member directory.
- The release-plz jobs pin the Rust toolchain, 1.100.1, instead of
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

The claim is about the reviewed tuple: release-plz 0.4.3 with Rust 1.100 (cargo
1.100), read and run at 1.100.0; the release jobs pin the patch release of that minor
that `.velnor/version-policy.toml` records. A version can start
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
- Steps that follow repository code and are recognised plumbing rather than moved: the generated
  verdict-shaped helpers (`inputs audit`, `check-metadata`, `image verify`, `tools-verify check` and
  the like), release packaging and the hand-written qualification steps. They are accepted by their
  exact shape, and a forged verdict is tracked in
  [#3782](https://github.com/tailrocks/velnor-new/issues/3782).
  `check-metadata` starts `cargo metadata`, so before it starts cargo it refuses a `rust-toolchain` or
  `rust-toolchain.toml` that names a `path`, in the working folder or any folder above it up to the repository
  root; rustup would otherwise run a cargo from the repository. It starts cargo with `MISE_NO_CONFIG=1` and
  without adding the repository to `MISE_TRUSTED_CONFIG_PATHS`, so no mise config of the repository is read:
  a `[env] _.source` script, an `exec()` template or a `[wrappers.cargo]` entry never runs, and the mise `cargo`
  wrapper hands over to the next `cargo` on `PATH`. `velnor-gen generate` and `velnor-gen check` still trust
  the checkout they are pointed at, because a developer runs them on their own repository.
- The repository's own generated workflows, listed in `job_trust_boundary_job_exceptions.rs`,
  each tied to its reviewed whole-job shape. `qualification.yml`: manual `workflow_dispatch` qualification jobs that run committed
  qualification scripts with the job token (read-only permissions), two fixed `curl` cancel steps with
  `actions: write`, and two `test -n` probes in the `id-token: write` jobs. `tag-ruleset-drift.yml`: the
  scheduled default-branch check that runs the committed `scripts/tag-ruleset-drift.mjs` with the
  admin-read token secret. The hand-written `repository-checks.yml` is covered by the same rules.
- Folded verdict steps: in a one-job workflow the `Dependency policy` and
  `Unused dependencies` steps and every short `[[lint]]` (`jactionlint`,
  `alint`, a mise task) run as the last steps of the `rust` job, after Cargo
  steps. A build script or test can write `GITHUB_ENV` or `GITHUB_PATH` before
  them and forge their result, and the folded steps run in a job with
  `cache-mode: write`. The owner chose this for the runner start each job costs.
  The fold keeps what it can: it never adds a write scope, a job-level gate or a
  credential to the job, and it refuses to join a job that holds the private
  sources App-key token, the release asset credential or a hand-off step (the
  `policy` job and the lints stay jobs there). A repository that needs the verdict of a lint to
  be independent of its tests sets `job = "own"` on that `[[lint]]`; the
  `policy` steps have no such key.
  The folded steps also run with the permissions of the `rust` job: the policy
  and lint jobs held `contents: read`, plus `actions: read` where the merge-group
  skip adds it, and the `rust` job holds `actions: read` always (never a write scope: the fold refuses a host that
  holds one).
- Hosted concurrency is a per-account limit, not a per-job one. The producer's
  hosted runner can queue behind the compiling jobs when the account is at its
  limit. Before helper 0.1.144 the compiling jobs then wait out their 15 minutes
  and fail, and the run is re-run. From 0.1.144 they wait until the producer has
  had its runner for 15 minutes, up to their own `timeout-minutes`, and hold
  their runners for that time. Separate capacity is a request, not a guarantee.
- A signed poisoned cache hit: on a warm hit `private-sources` seals the cached
  sources and signs them. A Sources entry that repository code saved in an
  earlier run (see the cache publication gap above) is therefore signed, and
  every consumer trusts it. The signature proves the copy came from
  `private-sources`, not that its bytes are clean. The restore is exact-key and
  privacy-gated, as today.
- `actions: read` for other keys: `reuse_pr_verdict` (the plan job), the
  private-source hand-off, the release-asset steps and the `rust-budget` job (a
  push or a schedule, never a pull request; it runs only the helper) read the
  Actions API in a job that checks the code out, so the scope covers the code that runs
  there. The merge-group lookup is the one reader that moved to a job of its
  own; these stay until they get the same treatment.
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
  toolchain `1.100.1`, not `stable`, and generation refuses a helper below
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
