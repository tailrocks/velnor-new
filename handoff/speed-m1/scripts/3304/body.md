## Why
`run_jit` raced `Session::open(...)` against `options.shutdown.cancelled()` in a biased `tokio::select!`. When shutdown won while the create-session request was in flight, the `Session::open` future was dropped: the broker held a session the runner never learned about, `Session` has no delete-on-drop, and `run_jit` returned before `session.close`. An immediate replacement runner could then hit session conflicts until the stale session expired. The enabling structure: session creation, a cancel-unsafe operation with a remote effect, was cancelled from outside by dropping its future.

Contract checked against actions/runner `d1eb12d4b115c301201de27d667284e1a80f2ab5`: the listener passes `HostContext.RunnerShutdownToken` to `CreateSessionAsync` (`src/Runner.Listener/Runner.cs` lines 454 and 477), and on exit calls `DeleteSessionAsync` (`Runner.cs` line 865) only when `_session` was set, that is after a create reply was processed (`src/Runner.Listener/MessageListener.cs` lines 195-215). Upstream therefore also loses a session whose create request was cancelled in flight. The upstream loss is at `MessageListener.cs` lines 115-118 (the create call) and 136-140 (the cancellation rethrow), and `Runner.cs` line 860 guards the delete behind `!skipSessionDeletion`. Velnor deliberately does better here: it waits a bounded grace for an in-flight create reply and closes the session, so no stale session blocks an immediate replacement runner. This is a recorded deviation toward safety, not a protocol contract change (the create and delete requests are unchanged).

## What
- `Session::open(config, os, retry_interval, token_backoff, shutdown, SessionTimeouts)` returns `Opened::{Session, Shutdown}` and owns its cancellation. `establish` checks `shutdown` before each create request and races the sign-in exchange and the retry sleep against it, because none of those has a remote effect. A create request that has been sent is awaited for `session_create_grace` (5 s) after shutdown, then abandoned. A session created while `shutdown` is cancelled is closed with `close()`, and `open` returns `Opened::Shutdown`.
- `run_jit` replaces the `select!` with `match Session::open(...)`, `Opened::Shutdown` returning `LifecycleOutcome::NoJob`. `Opened::Session` holds a `Box<Session>` (clippy `large_enum_variant`).
- `poll`'s recreation of an expired session passes a never-cancelled `JobCancel`: its behaviour is unchanged.
- `credential` and `oauth_credentials` moved to `lifecycle/session/credentials.rs` so `session.rs` stays under 400 lines.
- Tests: new `tests/it/lifecycle_session_shutdown.rs` (the issue named `lifecycle_session_create.rs`, which would have passed 400 lines): `shutdown_during_session_creation_closes_the_created_session`, `shutdown_before_the_create_request_sends_nothing`, and `shutdown_during_the_sign_in_before_session_creation_sends_no_session_request`. The mock broker gets `SessionCreate::Slow(Duration)` and `OAuthTokens::Slow(Duration)`.

Reviewed shapes the issue asked about:
- The two other biased selects in `run_jit`/`serve` (`dirs.prepare()`): no remote resource, left as is.
- `acquire_and_run`'s `acquired` select has the same shape and the acquire request does create a remote claim (`acquirejob` assigns the job to this runner), so a shutdown that drops it in flight leaves a claimed job that is never completed. The same rule cannot be applied without threading a stop signal through the shared run-service `retry` and the four public `acquire_job` callers (`protocol_acquire_renew.rs`, `protocol_broker.rs`, `protocol_http_guard.rs`, `redaction.rs`), a protocol API change, so it is not in this PR. Named deferred root cause, to be filed as its own task.
- `Session::poll` recreating an expired session (inside `wait_for_job`'s select and `cancel_poll`) has the same drop-in-flight shape. Same deferred cause.

## Proof
Test plan (no subagent reviewer in this task; for the goal manager's reviewer): the behavior is what the broker holds after `run_jit` returns when shutdown arrives during session creation.
- shutdown while the create request is in flight (reply delayed 500 ms): `NoJob`, one create and one delete request, no `acquirejob` (positive: the leak).
- shutdown already cancelled: `NoJob`, zero requests to `/broker/session` (negative: nothing sent).
- shutdown during a 30 s sign-in exchange: `NoJob` within the 15 s budget, no session request (the interruptible phase kept interruptible).
- existing `lifecycle_stops_waiting_for_a_session_when_shutdown_arrives` keeps shutdown during retries working with no delete.
- Existing tests could not cover the first case: no mock delayed the create reply.

Red under single-site breaks, then green:
```
break: create_session raced against shutdown (the old bug)   test(lifecycle_session_shutdown)  exit 100  shutdown_during_session_creation_closes_the_created_session  left: 0 right: 1
break: remove the before-create is_cancelled check            exit 100  lifecycle_session_create::lifecycle_stops_waiting_for_a_session_when_shutdown_arrives
break: remove the sign-in select                              exit 100  shutdown_during_the_sign_in_before_session_creation_sends_no_session_request  (15.9 s)
green test(lifecycle_session_shutdown)  --stress-count 10     exit 0   10/10 iterations passed
```
`shutdown_before_the_create_request_sends_nothing` is a guard: it passes on both the old and the new code, since the old `select!` was biased to shutdown.

Gate (run at c3a16e6234; the restack onto the latest #3077 head only adds its docs and CLI test):
```
cargo nextest run --locked -p velnor-runner --features test-support -E 'test(lifecycle_session) | test(a_job_not_found_completion) | test(another_completion_failure) | test(complete)'   exit 0  57 passed
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings   exit 0
cargo fmt --all --check   exit 0
cargo nextest run --locked -p velnor-runner --features test-support --no-fail-fast -E 'not test(native_mise)'   exit 100: 1148 passed, 3 failed
```
The 3 failures are load flakes or environment, present without this change on the base commit: `lifecycle_cancel::lifecycle_cancel_message_timeout_below_the_floor_still_lets_the_cleanup_finish`, `lifecycle_token_retry::lifecycle_retries_every_status_the_token_client_of_the_runner_retries` and `lifecycle_token_retry::lifecycle_signs_a_new_assertion_for_every_token_attempt` (failed on the base in a stress run too). All `native_mise_*` tests fail on this Mac only: they require mise 2026.11.10 and it has 2026.11.14.

## Done when
- [x] `shutdown_during_session_creation_closes_the_created_session` and `shutdown_before_the_create_request_sends_nothing` pass; the first fails with no delete received on the old code.
- [ ] `cargo nextest run -p velnor-runner` passes: 3 pre-existing load flakes above and the `native_mise_*` environment failures, all present on the base.
- [x] `cargo clippy ... -D warnings` prints no warning and `cargo fmt --check` exits 0.

Closes #3076

🤖 Generated with [Claude Code](https://claude.com/claude-code)



## Close limits and the stop grace
`Session::close()` takes no timeout argument. The session owns the shutdown token and `SessionTimeouts { create_grace, close, shutdown_close }`, and the limit follows from why the session ends: `close` (30 s) when no shutdown is pending, and `shutdown_close` (4 s), counted from the moment shutdown arrives, when one is pending at the start of the close or arrives during it (the deadline is the earlier of the two). `run_jit` and the create-during-shutdown branch of `Session::open` both call `close()`, so no call site picks a timeout. The production values are `SessionTimeouts::PRODUCTION`, which `cli.rs` and the test `Settings::new()` both use, so the shutdown tests run on the production numbers and no test injects a bound.

Grace table, by who stops `velnor-runner`:

| Path | Signal and grace | What the runner does |
|---|---|---|
| Rust-runner host (`crates/velnor-runner-host/src/rust_runner/job.rs:81`) | SIGKILL to the process group, no grace | Never reaches its close. The controller waits `JOB_STOP_WAIT` 15 s for jobs (`controller/stop.rs:12`) and `CLOSE_WAIT` 10 s for its own scale-set sessions (`controller/sessions.rs:11`); the broker session of the runner expires on its own. |
| Docker path (`owned_deletion/runner_logs.rs:362`) | Docker stop, `t: 10` | A shutdown before a job runs ends within 9 s (5 s create grace plus 4 s close), inside the 10 s. |
| Signal sent to `velnor-runner` directly | SIGTERM; a second signal ends it at once | Same as the Docker row. |

What a shutdown costs, by the state it finds:
- before the create request, during sign-in or a retry wait: 0 s, nothing sent, nothing to close;
- create request in flight: waits `create_grace` 5 s; if the reply comes, closes within 4 s (9 s at most), otherwise abandons the request and the session expires, as upstream's does;
- idle poll, work directory preparation, job acquire: leaves at once, closes within 4 s;
- a close already running (for example after an acknowledge that says the job is gone): cut to 4 s after the signal;
- a running job: waits for its cancel and completion budgets first, then closes within 4 s.
The normal close after a job or a poll stays at 30 s. The create request has `SESSION_TIMEOUT` 30 s (`protocol/broker.rs:22`); that is why the create wait is capped.

## Fix round (review at 964365c0)
- `shutdown_during_the_retry_wait_ends_before_the_retry_interval` (retry interval 60 s above `CANCEL_BUDGET`, cancel after the first session request).
- `shutdown_abandons_a_create_that_outlasts_the_grace` (create delayed 60 s, grace 200 ms).
- `/oauth/token` assertion added to `shutdown_before_the_create_request_sends_nothing`.
- Citations fixed in `docs/proposed/github-actions-reference.md`.
- Rebased onto main after #3276 merged.

Red under single-site breaks, then green (`--features test-support`, `test(shutdown_)`):
```
break: retry select replaced by a plain sleep     exit 100  FAIL shutdown_during_the_retry_wait_ends_before_the_retry_interval (16.0 s)
break: grace arm replaced by pending()             exit 100  FAIL shutdown_abandons_a_create_that_outlasts_the_grace (16.3 s)
break: sign-in select removed                      exit 100  FAIL shutdown_before_the_create_request_sends_nothing, shutdown_during_the_sign_in_before_session_creation_sends_no_session_request
green test(lifecycle_session) | test(shutdown_) --stress-count 10   exit 0  10/10 iterations passed
cargo fmt -p velnor-runner --check  exit 0
cargo check --locked -p velnor-runner (no features)  exit 0
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings  exit 0
alint --config .alint.yml --fail-on-warning check .  exit 0 (3 info findings in untouched docs/research files)
```

## Fix round 4 (review at 1ba06340)
- The common path was unbounded: shutdown while idle returned `NoJob` from `serve` and `run_jit` closed with the 30 s timeout. Now the limit follows from the session state (see the close section), so `run_jit`, the create branch and a close that began before the signal share one rule.
- The production cap is pinned: `RunJitOptions::session_timeouts` replaces the three duration fields, `SessionTimeouts::PRODUCTION` feeds both `cli.rs` and the test defaults, and the injected bound and grace setters are gone. The shutdown tests now rely on the 5 s grace and 4 s cap, with the DELETE delayed 60 s and a 15 s test budget.
- New tests: `shutdown_while_idle_ends_before_the_close_gets_an_answer` and `shutdown_during_a_close_that_began_without_it_bounds_that_close`. The doc item 14 of `docs/proposed/github-actions-reference.md` is rewritten for every path.
- Merged origin/main; the reference doc conflict was list numbering only (the item is now 14).

Red under single-site breaks, then green (`-p velnor-runner --features test-support`):
```
break: close_deadline ignores shutdown (30 s close, the old unbounded shape)   test(shutdown_)  exit 100  FAIL shutdown_while_idle_ends_before_the_close_gets_an_answer (16.0 s), shutdown_during_a_close_that_began_without_it_bounds_that_close (15.8 s), shutdown_ends_before_the_close_of_a_session_it_created_gets_an_answer (16.1 s)
break: SessionTimeouts::PRODUCTION.shutdown_close 4 s -> 30 s                  test(shutdown_)  exit 100  FAIL the same three (15.9 s to 16.1 s)
green test(lifecycle_session) | test(shutdown_) | the two token delete tests   exit 0  47 passed
green --stress-count 10 test(lifecycle_session) | test(shutdown_)                exit 0  10/10 iterations passed
cargo fmt --all --check  exit 0
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings  exit 0
cargo check --locked -p velnor-runner (no features)  exit 0
alint --config .alint.yml --fail-on-warning check .  exit 0 (info findings in untouched docs/research files)
```

