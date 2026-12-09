<!-- SPDX-FileCopyrightText: 2026 Alexey Zhokhov -->
<!-- SPDX-License-Identifier: Apache-2.0 -->

# Mac host credential

This runbook sets the credential that `velnor-host` uses to talk to GitHub for the repository `tailrocks/velnor-new`. The standard is one fine-grained personal access token (PAT) that the owner creates in the GitHub web interface. Creating the token is an owner action. An agent never creates, reads, prints or stores a token.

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

If you change a connection flag that is part of the connection identity, `connect` rejects the request with `Connection rejected.`. Rotation never needs that change.

## Job containers never get the token

The token stays in the host process and the Keychain. A job container receives only `ACTIONS_RUNNER_INPUT_JITCONFIG`, the short-lived just-in-time runner configuration. The host does not pass the token in the container environment, arguments or labels.

## Fallback: the `gh` OAuth token

Until the owner creates the fine-grained token, the host can register with the OAuth token of the signed-in `gh` command:

```sh
gh auth token --hostname github.com | velnor-host connect ...
```

The pipe sends the token straight to stdin, so it is never echoed or held in a shell variable. This token is broader than the host needs. It is not limited to one repository, and it carries every scope that `gh` holds. Use it only as a fallback, and replace it with the standard token.

## Later option

GitHub App authentication for `velnor-host` would remove the personal token. It is a later option and is not planned.
