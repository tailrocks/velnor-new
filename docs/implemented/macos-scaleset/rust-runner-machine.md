# Rust runner machine

The `rust-runner` launch mode runs every job in the OrbStack machine `velnor`. The host refuses any other shape and prints `orb delete velnor`; it never edits or recreates an existing machine.

## Shape

`ensure_machine` creates the machine as:

```text
orb create --isolated --isolate-network --disk <cap>G -a arm64 ubuntu velnor
```

The machine has no mount: nothing of the Mac's file system is shared with it, and nothing it writes lands outside its disk cap. It then checks the machine twice: what `orb list -f json` reports, and what is true inside the machine. The listing is configuration, and a configuration that is not applied yet looks like an applied one in it. Only the inside check proves what holds now, and it can prove the mounts, the sockets, the `mac` command and the disk cap. It cannot prove `isolate_network` or `forward_ssh_agent`: the host trusts those two flags as the listing reports them.

`orb list -f json` must report all of these:

- `config.isolated` and `config.isolate_network` are true, and `config.forward_ssh_agent` is false.
- `config.disk_limit_bytes` equals the cap.
- `config.mounts` is absent or empty.

Inside the machine, as root, on every call of `ensure_machine`:

- `fs.protected_hardlinks=1`, `fs.protected_symlinks=1` and `kernel.yama.ptrace_scope` of 1 or more (the job runs as the same user as its runner, and Yama at 1 keeps a step from attaching to the runner or reading its memory; a machine without Yama is refused as well). The runner also sets `PR_SET_DUMPABLE` to 0 as it starts, so `/proc/<pid>/environ`, `mem` and `fd` of the runner are closed to its own user.
- `nft`, `ip`, `btrfs` and `conntrack` exist. The host installs `nftables`, `btrfs-progs` and `conntrack` first, before any check that runs `btrfs`, so a stock machine provisions in one call. It refuses the machine when a tool is still missing (`sandbox-cleanup` runs `btrfs property set` to clear the read-only flag of a nested subvolume, and the network teardown runs `conntrack -D`).
- There is no mount of type `virtiofs`, `9p`, `fuse` or `fuse.*`, and no mount of any type at or under `/var/lib/velnor` or `/srv/velnor`, except at or under a job directory (`gen/work/<n>`, `gen/stage/<n>`; the sweep and the removal handle those, see [Job directories](#job-directories)). A machine created with a `--mount`, one whose mount is still applied after its configuration dropped it, and one with a btrfs bind mount over the layout are refused. This check runs first, before any repair of the layout, so a refused machine is left as found.
- No `fusermount` or `fusermount3` in `/usr/bin`, `/usr/sbin`, `/usr/local/bin`, `/usr/local/sbin`, `/bin` or `/sbin` has a setuid or setgid bit. Provisioning removes the bits on every call and the shape check refuses the machine (`MachineShape`) when one stays, so a job cannot add a FUSE mount through the setuid helper.
- `/mnt/mac` does not exist, and `find -H /opt/orbstack-guest -type s` prints nothing (`-H` follows a symlinked `/opt/orbstack-guest`).
- `/opt/orbstack-guest/bin/mac uname` fails. The host runs it in one `sh -c` that prints a marker after the refusal and takes the refusal as proved only when that command exits 0 and printed the marker. An `orb` failure (a stopped machine, a transport error) prints no marker and proves nothing.
- `/var/lib/velnor`, `/srv/velnor`, `gen`, `gen/work` and `gen/stage` are each in the btrfs subvolume that `gen`'s mount belongs to (`btrfs inspect-internal rootid` equals the mount's `subvolid`), and the qgroup of that subvolume has `max_referenced` equal to the cap. The subvolume of a path is not the subvolume of its mount: a nested subvolume at `gen` has its own, unlimited qgroup, so the host reads the id of each path itself and refuses the machine (`MachineShape`) when any differs.

## What the isolation flags do

`--isolated` removes the channels from the machine to the Mac's control plane: no docker, ssh-agent or host-control sockets in `/opt/orbstack-guest/run`, no `/mnt/mac`, no listener on the Mac's `127.0.0.1` through `host.orb.internal`. The `mac`, `orb` and `open` commands still exist in the machine as stubs of `/opt/orbstack-guest/bin/macctl`, but they cannot reach the Mac: `mac uname` fails with `dial: no such file or directory`, and `orb list` prints the same message yet exits 0, so never read the exit status of these stubs as an answer. `--isolate-network` and `--disk` have the effects described below.

## What they do not do

- `--isolate-network` does not stop the machine from reaching the Mac's other addresses: services on the Mac's bridge interface and LAN, other OrbStack machines, and the IPv6 address of `host.orb.internal` stay reachable. Only the per-job network namespace and the nftables table of the sandbox close that, and a job is only as confined as that sandbox. Two residuals stay: DNS goes to the Mac's resolver, and the host's own commands and the broker run in the machine's root network namespace, so they can reach the Mac.
- The default user of an OrbStack machine has passwordless sudo, and its `~/.bash_profile` runs before every `orb -m` command in its shell. The host therefore never runs a command as that user (see [Identity](#identity)).
- `--disk` is a limit on one btrfs qgroup, not a filesystem quota (see [Disk cap](#disk-cap)).

## Disk cap

The cap is set in `host.toml`:

```toml
[host.machine_disk]
store_budget_gib = 100
job_limit_gib = 64
job_slack_gib = 8
```

The cap is `store_budget_gib + max_jobs * (job_limit_gib + job_slack_gib)`. With the defaults above and `max_jobs = 1` it is 172 GiB. A value that overflows, sets `job_limit_gib` to 0 or above 4096, sets `max_jobs` above 1024 (the bounds of `--disk-limit-gib` and `--max-jobs` of the sandbox) or exceeds 16384 GiB fails the config parse.

OrbStack enforces `--disk` as `max_referenced` on the qgroup of the machine's subvolume (`/sys/fs/btrfs/<fsid>/qgroups/0_<subvolid>/max_referenced`). `ensure_machine` reads that value on every call and requires it to equal the cap, so a machine whose cap differs from the configuration, or has none, is refused.

What the qgroup counts is the data referenced by that subvolume. It does not count the data of a nested btrfs subvolume: any user can create one, and its qgroup has no limit. The host refuses a machine whose five layout paths are not all in the capped subvolume, but a job can still create a nested subvolume below `gen/work/<n>`. The cap therefore bounds the machine only together with the sandbox's own controls (the ioctl mask that refuses subvolume creation, the `st_dev` tripwire and the free-space floor of the sandbox). The sandbox is not part of the host, and this page makes no claim for it.

The host records `orbstack=<version> cap=<bytes>` in `/var/lib/velnor/cap-probe` inside the machine. When that record differs, it runs a probe that asks `fallocate` for one GiB more than the cap, on `/var/lib/velnor/.cap-probe` (outside every root a job sees). The probe and the removal of its file run in one root `sh -c`, so the file is gone whatever the result. The probe removes a symlink at its path first and creates the file exclusively, and the record is written the same way (a new file, then `mv -fT`), so neither follows a link planted at `.cap-probe` or `cap-probe.new`. The probe passes only when `fallocate` fails and its stderr (the host keeps the stderr of every guest command it reads) says `Disk quota exceeded`, or says `No space left on device` while `btrfs filesystem usage -b` reports `Free (estimated)` of at least twice the probe size: a full disk fails the same way and proves nothing about the cap, so an `ENOSPC` on a disk without that room refuses the machine (`MachineShape`). Any other failure (a missing `fallocate`, an unsupported call, an `orb` error) refuses it (`CapProbe`). It then rewrites the record. An OrbStack update, or a resized machine, therefore reruns the probe.

## Layout

All of it is on the machine's root btrfs, owned by root, and none of it is shared with the Mac:

| Path | Mode | Use |
|---|---|---|
| `/var/lib/velnor`, `bin`, `tools`, `crates`, `cache`, `git` | 0755 | Stores and the runner copy |
| `/var/lib/velnor/locks`, `aside`, `incoming`, `live` | 0700 | Never mounted into a sandbox |
| `/srv/velnor`, `gen`, `gen/work`, `gen/stage` | 0755 | Generations; the parents of the per-job `work/<reservation>` and `stage/<reservation>` dirs |

`/`, `/var`, `/var/lib` and `/srv` must be root-owned and not writable by group or other, or the host refuses the machine. The host lstats every store directory first. An entry that is not a directory (a symlink, a file) is refused with `MachineLayout` before any command changes anything: `install -d` would follow a link and change the mode of its target. A directory with the wrong mode is repaired; one owned by another user is refused by name (`StoreOwner`) and never re-owned. `/var/lib/velnor` and `/srv/velnor/gen` must both report `btrfs` from `stat -f -c %T`.

## Identity

Every host-to-guest command is built in one place and runs as root, with a cleared environment:

```text
orb -m velnor -u root /usr/bin/env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin LC_ALL=C <argv>
```

Only `orb list`, `orb create` and `orb version` run without `-m`.

The job user `velnor-job` is created when it is missing (`<home>` is `/home`):

```text
useradd --system --user-group --no-create-home --home-dir <home>/velnor-job --shell /usr/sbin/nologin velnor-job
```

`ensure_machine` reads the account as root and returns a `GuestUser` (`uid()`, `gid()`, `home()`; the fields are private and only the parser builds one) only when all of these hold:

- the uid and the gid are not 0 and the gid is not 27 (the `sudo` group);
- its only group is its own (`id -G` is its gid, `id -Gn` is `velnor-job`), so it is in none of `sudo`, `adm` or `orbstack`;
- its shell is `/usr/sbin/nologin` and its home is exactly `<home>/velnor-job`;
- nothing outside that home owns it: `find / -xdev` for files of its uid or gid prints nothing, except under `/srv/velnor/gen`, `/tmp` and `/var/tmp` where jobs write. This refuses a gid that is the renamed `shadow` group (it owns `/etc/shadow`) or a uid that owns system files;
- the uid is its alone: `getent passwd <uid>` and the full `getent passwd` name only `velnor-job` for that uid;
- the gid is its alone: `getent group <gid>` names only `velnor-job` with no member, and no other group and no other account (as primary gid) uses it; this refuses a uid or gid shared with the default user or with `sudo`, which file permissions would treat as the same identity;
- `sudo -n -l -U velnor-job` reports `User velnor-job is not allowed to run sudo on <host>.` and nothing else, with status 0. The host asks sudo for the resolved policy instead of searching the sudoers files for a name, so `ALL ALL=...`, `#<uid>`, `%#<gid>` and group rules count. A missing `sudo`, an error or any other report refuses the account.

An existing user that fails one of these is refused, not edited.

A machine whose root was ever compromised must be deleted, not re-checked. Every check here proves what is true now; none can prove that nothing was changed earlier (a replaced binary or library, a planted unit or kernel module). After a suspected escape, run `orb delete velnor`.

## Runner binary

`mise run velnor-runner:install` produces that file. It cross-compiles `velnor-runner` from the checked-out commit for `aarch64-unknown-linux-musl` with `cargo zigbuild` (through mise and mbx), checks that the result is a static aarch64 ELF, and swaps it in with a same-directory `rename` at `~/.local/share/velnor/bin/velnor-runner` (owner, mode 0700, no ACL), or at the one absolute path given as an argument. It refuses a tree with uncommitted tracked changes, so the installed binary is the build of the commit it prints (`commit=`, with `sha256=`). A rerun on the same commit prints the same four lines and leaves no temporary file. Nothing under `Shared/velnor/bin` survives the startup sweep, so the file must not be installed there.

The host copies its own `velnor-runner` (`VELNOR_RUNNER_BINARY`, default: next to the host executable) into a snapshot: an unlinked `0600` temporary file in the host store; the store directory is empty again afterwards. It opens the source with `O_NOFOLLOW` and checks it is an owned regular file closed to group and other and without an ACL (the same `ls -lde` check as the host store), and runs that check again on the open descriptor, which it ties to the path by file identity before and after the ACL listing. It hashes the source bytes while it writes the snapshot, and then streams that snapshot over `orb` stdin into `/var/lib/velnor/bin/.stage`, a root-only file, and checks its sha256 against the host digest. Only then does it `chmod 0755` the file and `mv -fT` it to `/var/lib/velnor/bin/velnor-runner`. `-T` treats the destination as a file, so a directory there makes `mv` fail instead of receiving the stage, and a symlink there is replaced, not followed. After the rename the host checks again that the installed path is a regular root-owned `0755` file with the expected digest, and removes it when it is not. A failed copy removes `.stage` and leaves the installed runner as it was. Nothing the machine can write outside its own disk is read as the runner. The digest a job records for the runner health is the digest of this verified copy in the machine, not of the host file. One process-wide lock serializes every refresh (the machine probe and each launch), and the snapshot is taken inside it, so a probe that started earlier never reinstalls an older runner over a newer one. Replacing the host runner takes effect at the next launch, not at the next restart: every launch refreshes the copy in the machine first (see [Launch](#launch)). A guest root that replaces the copy after the refresh, or a host user who can replace the snapshot source, already holds more than this check protects.

## Host store

The host store (the `Shared/velnor` folder of the macOS `Users` directory by default) holds only `host.lock`, the lock that allows one controller per store. It must be owned by the host user, closed to group and other and free of ACLs. It is not mounted into the machine. The startup sweep removes the trees earlier layouts left there: `bin`, `crates`, `tools`, `git`, `gen`, `cache`, `records`, `work`, `jit` and `trusted`. A symlink among them is unlinked, never followed.

## Public repositories

The host admits a public repository only when all of these hold: `--launch-mode rust-runner`, a job-authority policy for the connection, and `--source-policy-mode repository`. Any other combination is refused at `velnor-host connect` with a message that names the cause, before `host.toml` or the Keychain is touched.

`connect` reads the visibility from GitHub with the token it is given and saves `repository_visibility = "public"` in the connection. A private connection saves no such key, and the visibility is not part of the connection identity, so running `connect` again for the same connection refreshes it without orphaning the journal. Every call that verifies the repository passes the saved visibility down, and a live repository whose visibility differs from it is refused. The startup then holds with `the repository visibility differs from the one saved at connect; run velnor-host connect again to refresh it` until `connect` is run again.

Admitting a public repository does not admit a fork. A pull request whose head is in another repository launches nothing, on three independent layers: the source policy in `repository` mode refuses it (`fork_pull_request_denied`), the controller blocks it before it acquires the job, and the launch grant cannot give the trusted facts for it (see [Launch](#launch)).

## Launch

`start_job` never runs the runner itself. It starts the sandbox of the runner as root, with the cleared environment of [Identity](#identity):

```text
velnor-runner sandbox --profile job --reservation <n> --uid <uid> --gid <gid> --home <home> --work-dir /srv/velnor/gen/work/<n> --disk-limit-gib <job_limit_gib> --max-jobs <max_jobs> --stdin-frames -- velnor-runner run --jit - --work-dir /work
```

`uid`, `gid` and `home` are those of the `GuestUser` that `ensure_machine` returned. The controller keeps the latest one and passes it to every launch. `job_limit_gib` is the disk limit of [Disk cap](#disk-cap) and `max_jobs` is the one of `host.toml`; the sandbox divides the memory of the machine by it.

Before it starts the sandbox, a launch checks admission (the machine probe, a drain marker, the configuration and the runner health) and refreshes the runner copy of the machine as described in [Runner binary](#runner-binary). `start_job` then hashes the host runner again and refuses with `BinaryCopy`, before any sandbox call, when the copy in the machine differs from that digest. Admission is checked twice: when the launch begins, and again as the last step of the launch task, after the refresh and before `start_job` spawns the sandbox or sends a frame. The second check reads the drain marker from disk and a gate the controller closes when admission closes (a failed machine probe, a failing runner, a changed configuration, a stop). A launch that finds the gate closed starts nothing: its JIT is dropped, the reservation ends as `stopped` and its cleanup proof deletes the runner. The gate is read three times by the launch task: before it takes the refresh lock, after it holds the lock (so a launch that queued behind another refresh returns without refreshing once a stop closed the gate), and immediately before the sandbox is spawned, after the `BinaryCopy` check, so no host-side work sits between the last check and the spawn. A drain waits for a running job; it does not stop it, so a job that already started runs to its end. The controller closes the gate on every exit of its run loop, including the one that skips `stop` after a lost daemon lock.

A controller stop does not leave a launch behind. `stop` closes the gate and then waits for every launch task to return before it waits for jobs to end, proves cleanup or closes sessions, however long the guest calls of the refresh take (each is bounded by the orb deadline). So the cleanup proof of a reservation never runs while its launch can still spawn a sandbox, and the controller does not report `cleaned` or exit while one is in flight. A job that a launch task hands back after the slot is no longer launching is stopped and reaped, never dropped. The residual is a supervisor kill during a stop: `stop` can outlast the controller stop budget when a guest call hangs, and the launchd agent sets no `ExitTimeOut`, so launchd applies its default and kills the process. A sandbox that was already running then survives until the startup sweep of the next daemon start (see [Job directories](#job-directories)).

The JIT and the trusted facts of the launch never go into a file, a share or an argument. The host writes two frames to the standard input of the sandbox parent, from a thread, through a pipe: the JIT first, then the trusted facts. A frame is a 4-byte big-endian length and that many bytes, at most 64 KiB and never empty. The host refuses a JIT or a facts record outside that bound with `FrameDelivery` before it spawns anything, and it keeps the bytes in memory that is zeroed after the write. The sandbox parent hands the JIT to the runner through its own pipe, so the job tree never holds the host's pipe, writes the facts to a root-only file in a directory the job cannot see, and serves the runner's cache and git stores from those facts through one inherited socket (`VELNOR_BROKER_FD`); the job gets only the mirror of its repository and the cache scopes its event may read, read-only. [The sandbox](rust-runner-sandbox.md) describes what the job gets.

The facts come from the launch grant, which the controller verified against GitHub: the repository, the commit, the run, the event and, for a pull request, its number, its base branch and the fact that its head is in the same repository. A grant that cannot give them (a pull request from another repository, an event ref of another kind) launches nothing: the reservation ends as a failed start and its cleanup proof runs.

`start_job` always starts the job sandbox: one `velnor-runner sandbox --profile job` per start, the runner only after `--`, and the JIT and the trusted facts as two frames on its stdin, never a file or an argument. No code path starts `velnor-runner run` outside it. Exposure is opt-in through `--launch-mode rust-runner`, the job-authority policy and the machine checks; `velnor-host service stop` stops launching. The sandbox exit status `125` plus a record in `/run/velnor/jobs/<n>/breach.json` means the sandbox killed the job for a breach (disk, a foreign device, a full machine, too many processes, memory or a kill from inside). The host reads that record with the same root command builder, only after an exit of 125, and counts it as a failed job and not as a failed runner. A failed exit of any other status counts toward the runner-health breaker only when `/run/velnor/jobs/<n>/started.json` does not exist (see [the sandbox](rust-runner-sandbox.md#runner-failures-and-job-failures)).

## Job runtime cap

The host ends a job that is still running after `host.max_job_runtime_secs` (default 21600, the six hours of a GitHub job; 1 to 604800 is accepted). A step can stop the runner with `kill -STOP 2`, which no process of the sandbox notices, so the host does not wait for the sandbox to return. At the cap it kills the `orb` process group of the job, records the exit as `timed_out` and runs the cleanup proof of [Job directories](#job-directories), which kills the cgroup of the job. A `timed_out` job is not a runner failure.

## Job directories

A job's work and stage dirs are inside the machine, and the sandbox owns them. The cleanup proof of a job runs three steps, in this order:

1. The host lists the processes of the machine and kills those whose argument list names the job's work dir, then lists them again and requires none.
2. The host runs `velnor-runner sandbox-cleanup --reservation <n>` as root. It kills the cgroup of the job and waits until it is empty, tears down the network namespace, then removes `gen/work/<n>`, `gen/stage/<n>`, the constructed root and the run directory of the job.
3. The host removes the runner from the scale set.

The removal inside `sandbox-cleanup` is the guard against a mount: it reads `/proc/self/mountinfo` first and refuses (exit 70) a directory with a mount at or below it, and it refuses when the table is unreadable or empty. It also finds a mount at a directory whose name holds a space, a tab, a newline or a backslash, which `mountinfo` writes as an octal escape. `--one-file-system` and `find -xdev` are not used for this: the `st_dev` of a bind mount of a directory in the same subvolume equals its parent's, so they would not see it. A nested btrfs subvolume, which the ioctl mask of the sandbox keeps a job from creating but which can still appear in a job directory, is made writable with `btrfs property set -ts <subvolume> ro false`, flattened and removed, at most 64 per cleanup.

The exit status tells the outcomes apart: 0 is the proof, 70 is a wedge (a mount, an unreadable mount table, a directory that stays non-empty, more subvolumes than the bound) and anything else is held and retried like any other held proof, as is an `orb` failure. A wedge returns `JobDirsWedged` and quarantines the slot: it is not proven again, its runner stays registered, and it keeps its place among the `max_jobs` slots, so the machine admits one job fewer. Nothing retries it. Remove the directories by hand in the machine and restart the daemon.

The startup sweep kills every runner process of the machine, removes the trees earlier layouts left in the host store, then runs `velnor-runner sandbox-cleanup --all` as root. That removes the cgroups, the network namespaces, and every entry of `gen/work`, `gen/stage`, `/run/velnor-sandbox` and `/run/velnor/jobs` it can remove, and prints, one per line, the names of the entries it could not, exiting 0. A leftover whose name is a reservation number is quarantined at startup like one at runtime: it holds a slot, the controller starts and no new job reuses its number. A leftover with any other name is not a reservation and fails the sweep with `JobDirsWedged`. A sweep that finds the mount table unreadable removes nothing and fails with `JobDirsWedged`.

A new job takes the number after the last one handed out, skipping numbers in use or quarantined and wrapping to the lowest free number after `18446744073709551615`, so a leftover directory with that number cannot stall allocation. A quarantined slot does not count as running work: when `host.toml` changes, the daemon exits to reload it as soon as no job runs, and the new controller quarantines the same slots again at startup. Admission is `max_jobs` minus the quarantined slots.

## Guest user and job limit

The job runs as the `GuestUser` of [Identity](#identity): the sandbox drops to its uid, its gid and its home, and no other identity of the machine. The launcher passes `job_limit_gib` as `--disk-limit-gib` and `max_jobs` as `--max-jobs` to the sandbox.
