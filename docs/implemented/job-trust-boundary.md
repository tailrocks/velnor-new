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
- `check-config` reads the checkout of the verified commit. For a `git_only`
  package release-plz reads `.cargo/config` and `.cargo/config.toml` from the
  commit of the release tag instead, so a file there that differs from the
  checkout is not checked. Nothing runs from it today, because with
  `git_only` release-plz runs no `cargo publish` and no build; it is a known
  limit of `check-config`.
