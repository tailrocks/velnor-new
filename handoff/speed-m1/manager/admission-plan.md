# Admission stack fix round: approved test plan (tailrocks-test-reviewer, claude-sonnet-5-5, high, retroactive review)

The stack:

| PR | Closes | Head | Base |
|---|---|---|---|
| #3278 | #3037 | ba880b82 | main |
| #3287 | #3039 | d601a34c | 3278 |
| #3288 | #3040 | 2eed2740 | 3287 |
| #3299 | #3044 | 5c213ed7 | 3288 |

Goal-manager decision: apply every item. Migrate the out-of-scope `run_and_cancel_after_300ms` tests in this wave too, because they share the same root cause.

1. **#3278, velnor-ci `tests/it/fetch/token.rs`.**
   - Delete the 13 added lines that assert `GIT_CONFIG_KEY_n`/`VALUE_n` names.
   - Follow the precedent `fetch_unpinned.rs::git_under_the_token_refuses_a_local_repository_as_a_remote`. A fake trusted cargo runs the real `/usr/bin/git config --get http.followRedirects`, plus the real `/usr/bin/git ls-remote` (absolute path), under the environment velnor-ci gave it. It records stdout and exit status.
   - Assert that the value is `false`.
   - Break: remove `("http.followRedirects","false")` from `GUARDED_GIT_SETTINGS`. git then exits 1 with empty output.
   - Keep the existing GIT_ALLOW_PROTOCOL assertion.
2. **#3278, `native_checkout_preflight.rs`.**
   - Add `an_http_server_that_is_not_loopback_is_refused_before_its_first_step`.
   - Set it up with `rig.job_edit` with MARKER_STEP and server `http://velnor-admission.invalid/base`.
   - Assert all of:
     - exit code 1;
     - the refusal line contains `http://velnor-admission.invalid` and not `/base`;
     - `!ran_step_one`;
     - `!rig.trace().exists()`.
   - Break: in facts.rs, replace `url.scheme()=="http" && !is_loopback(&url)` with `false`.
   - Trim `src/broker/facts/tests/server.rs` to pure host classification:
     - refused: `localhost.example.com`, `10.0.0.5`, `[2001:db8::1]`;
     - admitted: `localhost`, `LOCALHOST`, `[::1]`;
     - assert only the `FactsError::Invalid{field:"server_url"}` variant;
     - drop the https/file cases and the vacuous `!contains("secret")`.
3. **#3278, `native_checkout_redirect.rs`.**
   - Delete `an_https_server_cannot_redirect_the_token_to_plain_http`. It goes red only when both settings are removed.
   - In `plain_http_git_server`, send the request head over the channel BEFORE writing the reply.
4. **#3287, `native_artifact_header_wait.rs`.**
   - `a_response_header_that_never_arrives_fails_by_the_header_wait`:
     - delete both arrival-gap bounds;
     - keep exit 1, the exact `failed after 5 retries` line, and exactly 5 arrivals with `VELNOR_ARTIFACT_HEADER_WAIT_MS=500`;
     - cap the guard at about 20 s with `finished_within`;
     - break: replace `within_idle(send, header_wait())` with a bare `send`, which hangs past the guard.
   - `a_slow_response_header_is_not_cut_by_the_chunk_deadline`:
     - set only `VELNOR_ARTIFACT_CALL_TIMEOUT_MS=300`, leaving header_wait at its default;
     - set the server header delay to 1500 ms;
     - break: replace `header_wait()` with `call_timeout()` in `get`.
   - The 31 s default test stays unchanged.
5. **#3299, `exec_cancel.rs`.**
   - Replace the time triggers with a trigger on an observed step-start marker. The step is `touch <scratch>/a.started; sleep 60`; poll for the file, then call `handle.shutdown()`.
   - Merge the two shutdown-only tests into one:
     - steps: `always(touch A; sleep 60)`, `always(echo cleanup)` ×2;
     - trigger: after A starts;
     - assert `JobResult::Failed` and outcomes `[Cancelled, Skipped, Skipped]`.
   - Breaks for the merged test:
     - `step.enabled && !shut_down` changed to `step.enabled`;
     - the `shut_down` arm of `stop_unless_surviving` made a no-op;
     - `interrupted_status` returning Cancelled on shutdown.
   - Delete `a_shutdown_after_a_cancel_keeps_the_job_canceled` and `a_shutdown_during_an_always_step_after_a_cancel_keeps_the_job_canceled`. `lifecycle_cancel_then_shutdown` covers them.
   - Migrate `cancel_kills_step_and_runs_always_steps` and `cancel_during_the_last_step_cancels_the_job`, which use `run_and_cancel_after_300ms`, to the same start-gated trigger.
6. **#3299, `lifecycle_cancel.rs` and `support/mock_broker.rs`.**
   - Replace the mock's time-based `after(300ms)` shutdown with a start-gated `HostedShutdownOnceStarted(PathBuf)` variant. It returns the shutdown on a Busy poll only once the step-start file exists, and a short 204 otherwise.
   - Use the existing `step_started_file` and the touching step from `hanging_cleanup`.
   - Migrate `a_hosted_runner_shutdown_message_completes_the_job_as_failed` and its sibling `a_job_cancellation_message_still_completes_the_job_as_canceled`.
7. **PR bodies.** Record that the tests were retroactively reviewed by an independent test reviewer, with this plan. Do not claim prior approval.
8. **Red/green.** An independent reviewer proves each break on the committed SHA. The builder still shows red/green locally.
