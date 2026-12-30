# Direct checks

`velnor-ci checks --base <SHA> <NAME>...` runs checks that the trusted base
commit declares, without a shell. Generated workflows do not call it yet.

## The spec

`.velnor/checks.toml`, read from `<SHA>` and never from the checkout:

```toml
programs = ["cargo"]

[[check]]
name = "tests"
run = ["cargo", "nextest", "run", "--locked"]
dir = "services/api"          # optional, inside the checkout
min_tests = 100               # optional, `cargo nextest run` only
env = ["DATABASE_URL"]        # optional variables passed through
```

`run` is executed as it is written: no shell, no expansion, no interpolation.

## What fails the step

Every named check is validated before the first one runs.

- `<SHA>` is not a full commit SHA, is `HEAD`, or is not an ancestor of `HEAD`,
  or the commit has no `.velnor/checks.toml`.
- In GitHub Actions, `<SHA>` is not the base the event names on the default
  branch: the base of a pull request or merge group that targets it, or
  `before` of a push to it. A pull request into another branch and every other
  event, `pull_request_target` included, name no base, so the command fails.
- A name is not declared, or the file has an unknown key, a repeated name, a
  program that `programs` does not list, a program named with a path, a shell
  or command wrapper, or a `dir` outside the checkout.
- `env` names a credential (`*_TOKEN`, `*_SECRET`, `*_PASSWORD`, signing, API,
  access and private keys), an `ACTIONS_`, `GIT_CONFIG`, `LD_` or `DYLD_`
  variable, or one that the step sets itself.
- The step's own environment holds a credential or a proxy variable with a user
  part, `$CARGO_HOME`, `$MISE_CARGO_HOME` or `~/.cargo` holds a credential file or a registry
  token, or the git configuration of the checkout holds an `extraheader`, a
  `credential.*` key, `core.sshCommand` or a URL with a credential.
- The checkout declares a Cargo alias under the subcommand of a `cargo`
  command, or, for a plugin subcommand such as `cargo hack clippy`, under any
  word before `--` (so `cargo nextest run -p xtask` is refused next to an
  `xtask` alias), or a `cargo` command uses `-C` before `--` (name the directory
  in `dir`), or, when the step pins no Rust channel itself, a channel file of the
  checkout names a local directory to run Rust from. This is checked for every
  command before the first one runs, and again before each one.
- A command fails, or `min_tests` is set and the nextest summary reports fewer
  tests or is absent.

## What a command gets

`git` and every program come from `PATH` without entries inside the checkout.
A command gets a cleared environment: that `PATH`, `CI`,
`LANG`, `LC_ALL`, `TERM`, `CARGO_TERM_COLOR`, the Rust channel variable,
`CARGO_HOME`, `MISE_CARGO_HOME`, the Rust and mise data directories, the `env`
names of its check, and a new empty `HOME` and `TMPDIR` that are removed
afterwards.

`MISE_CARGO_HOME` is the step's own value, else its `CARGO_HOME`, else
`~/.cargo`. Without it mise can point its shared Rust install at the scratch
`HOME`, and that link outlives the run. A registry credential under any of the
three refuses the run. So does a `HOME`, `CARGO_HOME`, `MISE_CARGO_HOME`,
`RUSTUP_HOME` or `MISE_DATA_DIR` that is relative, holds `..`, leads into the
checkout or runs through a link to nothing, and a default under `HOME` that
does. A command that sets its own `CARGO_HOME` and starts Cargo through
mise gets `MISE_CARGO_HOME` as its `CARGO_HOME` again.

A tool that resolves only through a version manager shim can fail to run,
because the empty `HOME` holds none of the manager's own state.

## What this is not

It does not stop the change from weakening what a command does: the change's
own sources and Cargo configuration apply, so a compiler wrapper or an `allow`
attribute can disarm a lint. An earlier command can also change the checkout
for a later one, so a check whose result matters needs its own job.

It is not a sandbox. A command runs as the same user as the step, so code
under test can still read files by absolute path (`~/.netrc`, `~/.ssh`), reach
local agents and sockets, use the network, write the runner's step files, and
leave processes running after its check. A version manager shim on `PATH` reads
the checkout's own configuration. Do not call it in a job that holds a secret or
a write permission, or uses one later. `min_tests`
guards against tests that stop running, not against a change that fakes the
output. Run untrusted code in the sandbox of `velnor-runner` or on a runner
that holds no secret.
