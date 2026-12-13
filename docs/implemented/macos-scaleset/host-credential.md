<!-- SPDX-FileCopyrightText: 2026 Alexey Zhokhov -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Mac host credential

This runbook sets the credential that `velnor-host` uses to talk to GitHub for the repository `tailrocks/velnor-new`. The standard is two fine-grained personal access tokens (PATs) that the owner creates in the GitHub web interface: a connection token and a release-read token. Creating the token is an owner action. An agent never creates, reads, prints or stores a token.

## Why the host needs a token

`velnor-host connect` reads one token from stdin and stores it in the macOS Keychain under the credential reference of the connection. It does not accept the token as a flag. The daemon uses it as a long-lived Bearer credential for these calls:

- Admin refresh. The host mints a registration token when it acquires a job and on a schedule (`crates/velnor-runner-host/src/listen.rs`, `refresh_admin`).
- Origin checks. The host reads workflow runs, pull requests, Git commits, Git trees and Git blobs to verify where a job came from (`workflow_run.rs`, `workflow_run/git_commit.rs` and `workflow_run/workflow_content.rs` in `crates/velnor-runner-github/src`).
- Repository lookup. `connect` reads the repository, including its visibility, with the token it is given.

## Standard token

Create the token as the repository owner at GitHub, under Settings, Developer settings, Personal access tokens, Fine-grained tokens. Use these values:

| Setting | Value |
|---|---|
| Repository access | Only select repositories: `tailrocks/velnor-new` |
| Administration | Read and write |
| Actions | Read-only |
| Contents | Read-only |
| Pull requests | Read-only |
| Metadata | Read-only |
| Other permissions | None |
| Expiration | At most 90 days |

Do not grant access to other repositories. Do not add other permissions.

Residual risk: `Administration` write is broader than registration alone. The same permission can also delete the repository and change branch protection. The host needs it to mint registration tokens, so the limits are the single-repository scope, the 90-day expiry and prompt rotation.

## Release-read credential

The connection token does not read the runner release. A second credential does: the release-read credential. A release build of `velnor-host` verifies the runner release before it launches job containers, and it uses only this credential for that check. The token flows in this order:

1. `ImageAuthority::load` reads the Keychain item named by `release_read_credential_ref()` (`launch/resource_probe/image_authority.rs:49-52`).
2. `as_provider_token` hands it to `ReleaseImageProvider::from_compiled_source` (`launch/resource_probe.rs:264-265`).
3. That builds a `NativeArtifactProvider` (`artifact_admission/mod.rs:108`).
4. `verified_runner_release` calls `runner_release::fetch_verified` (`artifact_admission/mod.rs:144`), which calls `fetch_verified_for`. The attestation requests are at `artifact_admission/runner_release.rs:80-81`.

A release build refuses to start the controller without it. `ImageAuthority::load` (`host_controller/loop.rs:97`) fails with a Keychain error when the host configuration has no release-read reference. Until the credential is stored, the readiness scan reports `waiting_for_credentials`. A host set up only with the steps above has no release-read credential.

### Token values

The owner creates a second fine-grained token. Do not reuse the connection token. The host rejects a configuration where the two credentials share one Keychain reference.

| Setting | Value |
|---|---|
| Repository access | Only select repositories: `tailrocks/velnor-new` |
| Contents | Read-only. Covers releases, tags and release assets. |
| Attestations | Read-only |
| Metadata | Read-only |
| Administration | None |
| Other permissions | None |
| Expiration | At most 90 days |

These values cover every GitHub call the release-read token makes, all against `tailrocks/velnor-new` (`artifact_admission/github.rs`):

- `GET repos/tailrocks/velnor-new/releases/tags/runner-<source sha>`. Reads the release.
- `GET repos/tailrocks/velnor-new/git/ref/tags/runner-<source sha>`. Reads the tag reference.
- `GET repos/tailrocks/velnor-new/git/tags/<tag sha>`. Reads an annotated tag, only when the reference points at a tag object.
- `GET repos/tailrocks/velnor-new/releases/assets/<id>`. Downloads the checksum and manifest assets. The host does not send the token on the redirect to `release-assets.githubusercontent.com`.
- `GET repos/tailrocks/velnor-new/attestations/sha256:<digest>`. Reads the attestations of the checksum and manifest assets.

### Import the credential

1. As the owner, create the token with the values above. Keep it out of shell history, files and chat.

2. Run `velnor-host connect ...` first. `credential import-release-read` fails with `Release-read credential import failed: invalid config` when `host.toml` does not exist in the state directory.

3. Pipe the token on stdin. The command has no token flag. Add `--state <dir>` only when the host uses a state directory other than the default Application Support directory.

   ```sh
   velnor-host credential import-release-read
   ```

4. Confirm that the command prints `Release-read credential imported.`.

5. Restart the daemon: `velnor-host service stop && velnor-host service start`.

The first import stores the token in the Keychain item `com.tailrocks.velnor.host/release-read` and writes that reference to `host.toml`. A later import reuses the reference already in `host.toml` and overwrites the stored token.

### Rotate the release-read credential

Rotate before the expiry date.

1. As the owner, create a new token with the values above.
2. Run `velnor-host credential import-release-read` with the new token piped on stdin.
3. Restart the daemon: `velnor-host service stop && velnor-host service start`. The daemon reads this credential once at startup in `ImageAuthority::load`. A configuration reload validates the Keychain item but does not swap the credential in use, so the old token stays active until the restart.
4. As the owner, delete the old token in the GitHub web interface.

## Connect with the token

1. As the owner, create the token with the values above. Keep it out of shell history, files and chat.
2. Run the same `velnor-host connect ...` flags that registered the connection, with the token piped on stdin. The command has no token flag.
3. Confirm that the command prints `Connection saved.`.

## Rotate the token

Rotate before the expiry date. The configuration is idempotent: running `connect` again with the same flags for the same connection identity replaces the stored token and keeps the connection and its journal.

1. As the owner, create a new token with the same values as the standard token.

2. Run the same `velnor-host connect ...` flags that you used before, with the new token piped on stdin.

3. Restart the daemon so that it reads the new token:

   ```sh
   velnor-host service stop && velnor-host service start
   ```

4. As the owner, delete the old token in the GitHub web interface.

`connect` rejects the request with `Connection rejected.` when a flag changes the identity of the stored connection or one of the shared host or Docker settings. Rotation needs neither change, so repeat the flags unchanged.

## Job containers never get the token

The token stays in the host process and the Keychain. The host sends the short-lived just-in-time runner configuration to the runner container over stdin, and the runner reads it as `ACTIONS_RUNNER_INPUT_JITCONFIG`. That is the only credential a job container receives. The container environment the host sets is `DOCKER_HOST` and `ACTIONS_RUNNER_HOOK_JOB_STARTED`. It does not contain the token.

## Fallback: the `gh` OAuth token

Until the owner creates the fine-grained token, the host can register with the OAuth token of the signed-in `gh` command:

```sh
gh auth token --hostname github.com | velnor-host connect ...
```

The pipe sends the token straight to stdin, so it is never echoed or held in a shell variable. The scopes of this token depend on how the `gh` login was created, so they vary by host. The owner checks them with `gh auth status`. The token is not limited to one repository. Broad scopes, such as organization admin or repository deletion, widen the blast radius far beyond what the host needs. Use it only as a fallback, and only for the connection token. It does not replace the release-read credential. To replace it with the standard token, follow [Rotate the token](#rotate-the-token), including the daemon restart. A running daemon keeps the credential it read at startup, so the Keychain update alone does not switch it.

## Later option

GitHub App authentication for `velnor-host` would remove the personal token. It is a later option and is not planned.
