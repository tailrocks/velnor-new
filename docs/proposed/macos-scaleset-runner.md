# macOS Scale Set runner

**Status:** Active specification. This document supersedes the conflicting
clauses of [the deferred self-hosted roadmap](../deferred/self-hosted-runner.md).
It is not a claim that live qualification or the example-org rollout has passed.

**Repository:** `tailrocks/velnor-new`. **First consumer:** `example-org/example-repo-2`.
**Host:** macOS, one explicitly selected local Docker engine. **Runtime:** the
unmodified official GitHub Actions runner, Ubuntu 26.04, `linux/amd64`, registered
with the Runner Scale Set protocol and JIT.

## 1. Selectors

```yaml
runs-on: ubuntu-26.04
runs-on: [velnor, ubuntu-26.04-scale-set]
```

The scale set name is `ubuntu-26.04-scale-set`. Register exactly the labels
`ubuntu-26.04-scale-set` and `velnor`. Do not register the hosted label
`ubuntu-26.04` on local workers. Do not implement Scale Sets as `--ephemeral`
plus workflow-job polling. The selector is routing, not authorization.

Host architecture, Docker VM architecture, container platform, and emulation are
separate facts. The primary profile is `linux/amd64`. On Apple Silicon the VM
may be `aarch64` and the container may run under emulation. Never record ARM64
as the x64 baseline. The ARM profile is `[docker] platform = "linux/arm64"`.
It needs its own selector: every scale set name is `<os>-<version>-arm-scale-set`,
such as `ubuntu-26.04-arm-scale-set`, and every other label is `velnor` or
another such ARM selector. A `linux/amd64` host takes no name or label that
contains `arm-scale-set`. A selector that breaks either rule is the error
`platform_selector`. An
ARM host selects only a native `aarch64` engine. Worker images are published
only for `linux/amd64`, so an ARM host does not start jobs from published
images.

Velnor does not implement an Actions interpreter and does not ship a Go sidecar.
The official runner handles actions, steps, logs, credentials, post steps,
services, cancellation, and completion. A container is not a hosted VM.

## 2. Packages

The runner packages (`crates/velnor-runner-*` and `crates/velnor-resource-probe`)
are members of the root workspace.

| Package | Owns | Must not own |
|---|---|---|
| `velnor-runner-core` | IDs, capacity, lifecycle transitions, ownership, evidence errors | HTTP, Docker, database, processes |
| `velnor-runner-github` | Scale Set wire client, auth refresh, registration, session, acquire, JIT, run census | Containers, task planning |
| `velnor-runner-host` | Journal, Docker ownership, workers, Keychain, launchd, IPC, recovery | Step interpretation, a second task graph |
| `velnor-runner-cli` | `velnor-host` parsing and presentation | Scheduling |
| `velnor-resource-probe` | Guest probe binary, fixed-path numeric procfs/cgroup/statvfs parsers, bounded schema | Host supervisor, network |
| `velnor-runner-attestation` | `velnor-runner-attestation-helper` binary: one bounded stdin request, Sigstore bundle and Fulcio claim verification against the pinned production TUF root, private TUF cache | Docker, journal, GitHub release fetch, host state |

Direction: CLI to host to GitHub and core; GitHub to core. The host runs the
attestation helper as a separate process and never links it. No runner crate
depends on the Rust, Tofu, Mise, renderer, or orchestrator crates. No generator
crate depends on runner crates. The host may use pure
`velnor-actions-contract` types at the evidence boundary only.

`velnor-actions` remains the only workflow generator.

## 3. Operator

Commands: `connect`, `status` (`--json`), `doctor` (read-only unless `--probe`),
`logs`, `drain`, `resume`, `service install|start|stop|uninstall`, `daemon run`,
`compare`, `disconnect`.

`connect` is idempotent. It persists the selected Docker context and engine
identity and never switches providers silently. `github.credential_ref` is the
authoritative credential location and must contain exactly one separator in
`keychain:<service>/<account>`, with both components nonempty and free of slash,
whitespace, and control characters.
`connect` stores stdin under that pair and retains an existing pair on an
idempotent reconnect; `daemon run` and readiness load the same configured pair.
No fallback account is consulted. No PAT on argv. No secret in TOML. Ready means
bounded readiness, not "a process exists".

One host controller manages separate repository connections.
All connections share one capacity budget and the selected Docker engine.
A second connection must use the same host resource settings.
Each connection keeps separate credentials and Scale Set records.
A second daemon fails before it opens another session.

`disconnect` drains and deletes only remote resources this controller recorded
as created. Adopting a set does not allow deleting it. Stop and restart do not
delete the set.

States include `waiting_for_engine`, `waiting_for_credentials`, `reconciling`,
`ready`, `draining`, and `degraded`.

The read-only `status` and `doctor` observer must not report `ready` from an
empty journal alone. It can report prerequisite failures or `reconciling`;
`ready` requires a bounded controller-owned snapshot proving Docker ownership,
journal state, and GitHub session/runner state agree. The CLI runs its current
partial observer in a private child process and kills and reaps that child at
the shared deadline; the child receives no secret argv, environment, or output.
Config reads require a regular file and size cap. Journal inspection has a
bounded file size, row count, and query deadline; exhausting any bound is
degraded. A confirmed missing configuration or absent credential may report
`waiting_for_credentials`; malformed, nonregular, oversized, and unreadable
configuration reports `degraded`.

Per-user LaunchAgent runs `velnor-host daemon run` in the foreground. No
double-fork. State under `~/Library/Application Support/Velnor/`. Logs under
`~/Library/Logs/Velnor/`. Private Unix socket. Not a root LaunchDaemon.

Default `max_jobs` is 1. Qualification must prove `N>1`. One host-wide capacity
authority. A permit covers the top-level job lifecycle until cleanup is proven.
Reserved, acquiring, uncertain, provisioning, idle, running, finishing,
cleaning, and quarantined states all occupy a slot.
A Docker 404 or explicit `exited`/`dead` status is required before a recorded
container can be treated as absent or stopped. A missing or empty `Status` is
uncertain even when `Running` is false; the permit stays occupied until pair
cleanup is proven.

## 4. Protocol

Authority: `actions/scaleset` `e6daac702355cdb5b880b4fbdcf6d85dcd9e48e5`
(`client.go`, `session_client.go`, `listener/listener.go`, `types.go`). Do not vendor the
Go module.

- Actions service base from registration. Query `api-version=6.0-preview`.
- Scale set path `_apis/runtime/runnerscalesets`.
- JIT is `POST /_apis/runtime/runnerscalesets/{id}/generatejitconfig`. Not the
  classic repository `generate-jitconfig` route.
- Acquire is `POST .../{id}/acquirejobs` with a JSON array of int64 request ids.
  Response is `{count, value}`. Partial success keeps only returned ids that
  were requested. An unusable success response or server failure keeps the
  reservation. After a requested id is acquired, a later JIT conflict does not
  settle that acquisition; keep the reservation uncertain and do not retry it.
- Poll header `X-ScaleSetMaxCapacity` is total capacity, not free slots.
- HTTP 202 is an empty poll, not an error, and is not acknowledged.
- Queue envelope `messageType` must be `RunnerScaleSetJobMessages`. `body` is a
  string containing a JSON array. A missing or null `body` decodes as the empty
  string, as Go's `runnerScaleSetMessageResponse.Body string` does, so a
  statistics-only message is accepted with no jobs. Inner kinds: `JobAvailable`,
  `JobAssigned`, `JobStarted`, `JobCompleted`. Unknown inner kinds are visible
  and not silently acknowledged.
- `JobMessageBase.JobID` is a Go `string`: the native `jobId` is an opaque,
  bounded (256 bytes, no control characters) identifier, not a numeric
  workflow-job API id. A JSON number is still accepted when positive.
- Each job message keeps its source values `ownerName`, `repositoryName`,
  `jobWorkflowRef`, `workflowRunId` and `eventName` (`SourceMetadata`). A
  missing value stays absent; `SourceMetadata::complete` returns them only when
  every value is present, non-blank and the run id is positive.
- `statistics` on the envelope may be null or omitted. Both mean absent. A
  present object always carries the seven counters. `totalAssignedJobs` is
  population authority. Do not add it to local reservations.
- Message id 0 is real. The `lastMessageId` query is omitted when the cursor is
  not greater than 0. Synthetic initial id `-1` is not acknowledged.
- Create sends `RunnerSetting` (Pascal-case JSON key) with `disableUpdate: true`.
  Re-read after create, adopt, and create races. Refuse the set if the server
  does not keep updates disabled, or if name, scope, or labels disagree. Get by
  name or id takes the caller's expected selector labels: the server's label
  set must equal them exactly (order-free, no duplicates), must include
  `velnor` and the set name, and must never include the hosted `ubuntu-26.04`
  label. A created set is checked against the labels it was created with (the
  set name alone when none were sent).
- 401 on session calls refreshes once, single-flight. 403 is an authorization
  defect, not an infinite retry.
- Acknowledge only when the batch is replay-safe. Never acknowledge an
  unacquired offer that is the only retained copy of the work.

Persist intent, then perform the external call, then record success or
uncertainty. Do not hold a database transaction across HTTP or Docker. `Drop`
does not free a durable slot. Restart reconciles journal, exact Docker objects,
and GitHub state before advertising capacity, and adopts still-running owned
workers. Pending or uncertain rows lack enough durable stage and remote-operation
identity to settle an interrupted acquire or JIT request from Docker state alone;
retain their slot and owned volumes until an authoritative settlement mechanism
exists. On first open, the journal validates its version before schema mutation,
then migrates version-zero rows transactionally. Failed launch rows become
uncertain; pending and uncertain launch rows also have local cleanup proof
cleared. The old schema cannot distinguish a rejected request from a remote
effect with an unusable response, and Docker cleanup does not settle GitHub
state. This may conservatively retain an old definite rejection. Unknown journal
versions and malformed migrations fail closed without partial schema changes.
An engine identity change stops automatic mutation.

Pre-JIT bootstrap recovery records an immutable target identity for each owned
object it finds and removes that exact target. Recorded create responses also
supply target identity. A target receipt survives lease changes and restarts,
including a crash after Docker deletes an object but before the journal records
success. When a claimed create remains absent after its grace period, recovery
records that absence, retires earlier owned objects, and releases the reservation.
An absent deterministic name does not prove that the original request cannot
publish later: retirement fences keep a late object from being bound or started.
Recovery never retries the original create or start request. Ownership mismatches
retain capacity and leave the conflicting object intact.

Disabled runner self-update is a registration invariant. Do not patch the
official runner. Do not spoof `/proc` to bypass `AssertCompatibleOS`.

## 5. Worker topology

Each admitted job gets one unmodified official runner container plus that
worker's private DinD engine. The runner container is not privileged. The job
does not receive the outer Docker socket, host home, Keychain, SSH agent,
controller config, or management tokens.

Every `official-runner` host configuration must set four per-job budgets and
the operational memory reserve under `[host.resources]`: `runner_cpu_millicores`,
`runner_memory_bytes`, `dind_cpu_millicores`, `dind_memory_bytes`, and
`operational_memory_reserve_bytes`. CPU values are millicores; memory values
are bytes. There are no resource defaults. The reserve setting must be positive.
The shared memory reserve adds that operator-supplied margin to the probe's
fixed 128 MiB memory cap; checked arithmetic rejects a sum that does not fit a
signed 64-bit byte count. The controller validates each Docker limit, checked
pair totals, and the selected daemon's CPU count before it opens a job session.
It applies the runner limits to the unprivileged runner container and the DinD
limits to the private privileged DinD container. Swap is limited to each
container's memory limit. The budgets, `docker.context` and `docker.endpoint`
apply to `official-runner` only, and `rust-runner` rejects them.

Set the operational reserve from measured peak guest-side shim, kernel, daemon,
and controller-startup memory growth, plus an explicit safety allowance. The
1 GiB value used in initial qualification fixtures is provisional. Production
admission remains unqualified until the live measurement gate passes against
the same final image, budget, and engine.

The configured pair CPU and memory totals are the per-job admission costs.
Admission must also account for already occupied jobs and measured guest CPU,
available memory, and Docker-root free space. Those measurements describe
current headroom; they are not durable quotas. In particular, Docker named
volumes have no per-job storage-size limit here. Free-space checks cannot stop
a job from consuming the remaining Docker-root storage, so enforced storage
isolation remains unproven.

The production resource-admission path, guest measurements, and controller-only
probe boundary are specified in the [Scale Set resource-admission contract](runner-resource-admission.md).
The probe lifecycle is specified in the [controller resource-probe contract](resource-probe-controller.md).

`/var/run/docker.sock` inside the runner and inside the private daemon resolves
to that worker's socket, never the outer engine socket. Named volumes back
work, temp, actions, tools, and the socket. After a durable provision intent,
the controller delivers raw JIT on a short-lived stdin or inherited-fd-3
channel. The entrypoint passes it to the official `Runner.Listener` only in a
short-lived `ACTIONS_RUNNER_INPUT_JITCONFIG` assignment on `exec`; JIT is not
an argument. The maximum raw JIT size is 131040 bytes.
The calculation uses the 131072-byte Linux limit for one exec string on a system with 4-KiB pages.
This limit includes the environment key, `=`, and the final NUL. Raw JIT is absent from Docker
`Config.Env`, `Cmd`, labels, image layers, host argv, journal, TOML, launchd
plist, and evidence archives.
Controller API credentials never enter the runner.

JIT `workFolder` is `_work`, relative to the official runner root at
`/home/runner`, so the job work directory resolves to `/home/runner/_work`.
The controller creates fresh, nonce-named tmpfs-backed Docker volumes for
Runner home and Work. It mounts each same volume into both the Runner and DinD
containers with `NoCopy`; Docker image copy-up is not used to initialize these
volumes or to prove their contents. Before the pair starts, an owned storage
initializer applies the required layout, owner, and mode to those exact
volumes and persists its structured readiness result. The initializer stays
held while the exact Runner/DinD pair mounts the volumes. The controller
records and verifies that pair-mounted handoff before releasing and removing
the initializer and marking storage ready. This proves the resulting owned
layout, not that the volumes began empty. The entrypoint stages raw JIT in a
container-local mode-`0600` `/tmp` file and removes it before starting the
listener. It does not persist raw JIT in the named work volume. The official
runner treats `jitconfig` as a secret input.
It removes the environment key from its managed environment while parsing it.
It may then make its own one-job configuration and credential files under `/home/runner`. Those
files are within that runner container's JIT credential lifetime and should
be removed when the container is destroyed. The JIT is not confidential from
the job it starts: same-UID job processes may examine the listener's initial
`/proc/1/environ` and runner files accessible to that UID. The runner container
is a per-job boundary, not a secrecy boundary from its job. The controller's
API credentials remain controller-only. The synthetic `jit-input-test.sh`
fixture does a check of the input channel only.
It does not run the official listener or prove same-job, sibling-container, or host process isolation.
Host and sibling-container PID isolation remain live verification gates.
Checkout, tools, and job workspace use the shared writable volume for the
runner user.

Delete only objects whose immutable id matches the journal. Names are not
delete authority. Foreign objects survive. A missing delete response is not
success. No host-wide prune. No prefix delete.

## 6. Generator routing

Schema 2 is the routing revision. Schema 1 is unchanged and still emits hosted
`runs-on: ubuntu-26.04` only. `velnor-actions config migrate --to 2` prints the
proposed config. `--write` persists that same text. Preview does not write.
Migration does not treat `runner_label` as a provider name.

Modes: `hosted`, `scale-set`, `both`. An explicit dispatch mode overrides
configured `execution.mode`. In `both`, every eligible verification workload
runs in both lanes with the same source, plan, task, and tool inputs. Trusted
control jobs and single-writer publish, deploy, release, and baseline promotion
stay single and hosted. A hosted catalog label cannot appear on a scale-set
selector.

Only `verification` entries in the shared `[[workflow.tasks]]` list follow
the paired-lane eligibility rule. Linux x64 verification tasks emit both
hosted and Scale Set jobs in `both`, and `Required` waits for both. In
`hosted` or `scale-set`, each Linux verification task emits only its selected
lane. Build and NativeImage variants remain hosted-only in every mode; a
Scale Set profile override for either variant is rejected.
macOS ARM64 tasks remain hosted in all modes because the Scale Set contract is
Linux/amd64; they stay in `Required` but do not provide paired qualification.

Paired qualification does not treat one lane's cached success as execution of
the other. Comparison fails or returns `NOT_PROVEN` for a missing lane,
duplicate or conflicting result, skipped, cancelled, timed-out, or failed job,
wrong source, attempt, plan, or profile, missing or swapped artifact, unknown
runner, omitted API page, cached-success substitution, or an unsafe archive.

Qualification, image-release, macOS-binary-release, and monitoring workflows are
emitted by `velnor-actions`, not patched after generation.

## 7. Gates

`docs/implemented/macos-scaleset/` records G0–G8. Each row is `PASS`, `FAIL`,
`BLOCKED_EXTERNAL`, or `NOT_RUN`. A skipped test is not a pass. Live GitHub,
launchd, signing, and example-org verdicts stay external oracles. Local tests do
not mark G4, G6 launchd, G7, or G8 `PASS`.

## 8. Out of scope

Kubernetes, ARC, Velnor-managed VMs, Firecracker, libvirt, fleet provisioning,
a Linux-host controller, native Darwin or Xcode jobs, a dashboard or TUI, a Go
sidecar, a second workflow interpreter, a new distributed cache, multi-repository
capacity pools, and example-org production deploys.
