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

One exception exists: release-plz runs with the release App token in the
`release-pr` and `tag` jobs. It reads the repository's `release-plz.toml` and
manifests, and runs `cargo metadata`, `cargo update --workspace`,
`cargo package --list` and `cargo publish`, so the rule holds only while
`velnor-ci release check-config` has refused, before the token exists, every
setting that lets release-plz build or run repository code. The precondition
is stated in [repo-verification.md](ci-maintenance/repo-verification.md#everything-goes-through-mbx).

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

## Where the generated workflows put the boundary

| Concern | Job |
|---|---|
| Required verdict | `required`, which runs no repository code |
| Upload verification, cache waste check (token) | `rust-trim` and `cache`, which run no repository code |
| Release tokens (GitHub App token, `contents: write`) | release jobs that run no repository code, fed by artifacts; the `release-pr` and `tag` jobs are the exception and run release-plz only after `velnor-ci release check-config` (see the gaps below) |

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
- release-plz with the release App token in `release-pr` and `tag`: it is the
  exception to the rule above, and it holds only while `check-config` refuses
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
