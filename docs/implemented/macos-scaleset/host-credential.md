<!-- SPDX-FileCopyrightText: 2026 Alexey Zhokhov -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Mac host credential

This runbook sets the credential that `velnor-host` uses to talk to GitHub for the repository `tailrocks/velnor-new`. The standard is one fine-grained personal access token (PAT) that the owner creates in the GitHub web interface. Creating the token is an owner action. An agent never creates, reads, prints or stores a token.

## Why the host needs a token

`velnor-host connect` reads one token from stdin and stores it in the macOS Keychain under the credential reference of the connection. It does not accept the token as a flag. The daemon uses it as a long-lived Bearer credential for these calls:

- Admin refresh. The host mints a registration token when it acquires a job and on a schedule (`crates/velnor-runner-host/src/listen.rs`, `refresh_admin`).
- Origin checks. The host reads workflow runs, pull requests, Git commits, Git trees and Git blobs to verify where a job came from (`workflow_run.rs`, `workflow_run/git_commit.rs` and `workflow_run/workflow_content.rs` in `crates/velnor-runner-github/src`).
- Release attestation lookup. On the launch path the host reads `GET /repos/tailrocks/velnor-new/attestations/sha256:<digest>` to verify the runner release (`artifact_admission/runner_release.rs`, `artifact_admission/github.rs`). GitHub requires the `Attestations` read permission for this call.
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
| Attestations | Read-only |
| Metadata | Read-only |
| Other permissions | None |
| Expiration | At most 90 days |

Do not grant access to other repositories. Do not add other permissions.

Residual risk: `Administration` write is broader than registration alone. The same permission can also delete the repository and change branch protection. The host needs it to mint registration tokens, so the limits are the single-repository scope, the 90-day expiry and prompt rotation.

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

The pipe sends the token straight to stdin, so it is never echoed or held in a shell variable. This token is broader than the host needs. It is not limited to one repository, and its scopes are `repo`, `read:org` and `gist`, and `repo` is read and write on every repository the owner can access. Use it only as a fallback. To replace it with the standard token, follow [Rotate the token](#rotate-the-token), including the daemon restart. A running daemon keeps the credential it read at startup, so the Keychain update alone does not switch it.

## Later option

GitHub App authentication for `velnor-host` would remove the personal token. It is a later option and is not planned.
