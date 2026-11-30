# Goal: build the Homebrew M1 plans end to end, fully autonomously

## Outcome
Every issue under these two initiatives is closed, each through its own verified, reviewed and merged pull request, or, for an Owner task, through its Done-when evidence:

1. tailrocks: https://github.com/tailrocks/velnor-new/issues/3159 (project https://github.com/orgs/tailrocks/projects/14)
2. jackin-project: https://github.com/jackin-project/jackin/issues/1341 (project https://github.com/orgs/jackin-project/projects/1)

## How to work
- Use the skill taskrock-goal: run `$taskrock:taskrock-goal https://github.com/tailrocks/velnor-new/issues/3159`, and in the same loop `$taskrock:taskrock-goal https://github.com/jackin-project/jackin/issues/1341`. Alternate between the two links each time one of them has no ready task. Many jackin tasks are blocked by tailrocks issues and become ready as those close.
- Builders use the skill taskrock-issue. Each task's routing fields decide who builds and who reviews. Every builder and every reviewer runs in Codex (runtime `codex`) on exactly the model and effort the task names. The only allowed models are `gpt-6-luna` and `gpt-6.1-terra` for builders and `gpt-6.2-sol` for reviewers. Never use `gpt-6.2-astra` or any other model, and never review with the builder's model. If a task names another model, treat it as a plan error: do not build it, and file a Bug under its parent.
- Start each builder and reviewer with the task's model and effort, for example `codex exec -m <model> -c model_reasoning_effort=<effort> "<prompt>"`, in its own worktree of the repository. Run independent ready tasks in parallel.
- Merge only through the taskrock-goal gate: every check passed, the newest verdict is `VERDICT: PASS head=<sha>` from the task's reviewer, and the body has `Closes #<n>`. A pull request that touches a CODEOWNERS path of a tap (`.github/`, `.velnor/`, `CODEOWNERS`, `scripts/`, `mise.toml`, `mise.lock`, `lib/`) is merged with `gh pr merge <pr> --admin --squash --match-head-commit <sha>` after the same gate. This machine's `gh` is signed in as the repository owner and admin.
- Follow each repository's AGENTS.md and the task text exactly. Commit with `git commit -s` as Alexey Zhokhov <alexey@zhokhov.com>. Never force-push a default branch, never rewrite published history, and never bypass a check except with the admin merge above.

## Owner tasks
The owner has authorized you to act as the owner for every Owner task. Do it yourself, on this Mac, whenever every step can be done with `gh`, `git`, `brew` or the GitHub REST API as the signed-in owner account. That includes pushing release and lab tags, rulesets, repository and Actions settings, environments, `gh secret set`, installing with brew on this Mac, and the Mac checks. Run every Done-when command, post the commands and their output as a comment on the issue, then close it.

An Owner task that asks for a decision is yours to decide. The owner has delegated every such decision to you. This includes the hand-offs that taskrock-goal files after `review.max_rounds`. Take the task's Recommended answer unless the repository or the evidence proves it wrong; in that case, take the safest answer that keeps the plan's Outcome. Post the decision as a comment, in the place the Done when names, then close the Owner task. Carry out the decision at once: replan with `taskrock edit --replan`, or file the successor task with the taskrock-goal "File an issue" procedure, routed by the rules above, and build it.

Some steps need the GitHub web UI: creating a GitHub App, downloading its private key, approving new App permissions on an installation, or installing an App on a repository. Do them yourself with computer use, in the browser on this Mac, signed in as the owner. Keep every downloaded private key outside the repositories, store it as the secret the task names with `gh secret set`, then delete the local copy. Run the task's Done-when checks, comment on the task, and close it.

You cannot sign in through 1Password. When a step needs a 1Password unlock or sign-in, append one line to `/Users/donbeave/Projects/tailrocks/.goals/needs-user.txt`: `NEEDS-USER <task link>: <exactly what to unlock or approve>`. Leave the task open and go on with every task that does not depend on it. Retry the step after each 30-minute wait. Write to that file for nothing else.

## Never stop while work remains
Never let the goal stall, and never end it while any issue under either link is open. When the only open tasks wait on a 1Password step recorded in `needs-user.txt`, do not stop. Wait 30 minutes, check whether each App is installed, then check `taskrock ready` again for both links. To check an App, use `gh api orgs/<org>/installations --jq '.installations[].app_slug'`, and look for the App's secrets with `gh secret list`. As soon as an App is installed and its key is in place, finish that Owner task with the CLI and go on building. Repeat this indefinitely.

## Never stop to ask
- Never ask the user a question and never wait for input. Decide from the issue text, the repository and the plan. When a decision is missing, make it yourself as "Owner tasks" describes, record it on the issue, and go on.
- When a task is wrong, a review fails `review.max_rounds` times, or a tool blocks you, follow taskrock-goal to release the task and file the Owner or Bug issue. Then decide that Owner task yourself at once, as "Owner tasks" describes, or triage and build the Bug. Never leave a decision waiting for the user.
- When GitHub rate-limits you, wait for the reset and continue. When a session or context ends, start again with `taskrock ready <link> --json`. The state lives on GitHub.

## Stop
Stop only when every issue under both links is closed. A taskrock-goal stop state of "waiting on the owner" is not a stop here: decide the decisions yourself, and wait out the UI steps as "Never stop while work remains" says. At the end, print:
- every merged pull request;
- every closed Owner task;
- every Owner task still open with the UI steps it needs;
- every Bug you filed;
- every task handed to the user, with its reason.

## Supervisor changes
- 2026-11-29: A turn was blocked by the provider safety filter ("This content can't be shown … cybersecurity requests") right after raw builder log tails were printed into the manager context. The work is authorized release engineering on the owner's own repositories; describe it plainly and never disguise it. Never print raw worker logs, diffs of security tooling, tokens, keys or credential output into your own context. Read a worker's result file and exit status only, and ask the worker for a short sanitized summary when you need detail. Redact secrets everywhere.
- 2026-11-29: Do not loop on short "wait for agents" polls. While workers run, start other ready tasks, or wait with a long wait.
- 2026-11-30: #3177 failed 12 review rounds across 4 PRs because its Done-when was open-ended. The supervisor replanned it: #3177 is now a closed list of named cases (PASS fails closed); new velnor-lab#417 fixes the lab dispatch (unquoted YAML yes/no); new #3373 is the PASS-path verifier; owner decision #3374 is yours to decide with its Recommended answer. Every Done-when has the reviewer rule: FAIL only for a listed case or a false accept or false reject on the committed fixtures, and every other finding is filed as a follow-up that does not block merge. Tell each reviewer this rule.
- 2026-11-30: A failing check that the ruleset does not require, and that the change did not cause, does not hold a merge. Example: velnor-lab PR #418's `Cache` check fails with "lab v0.0.0 compiled despite usable restored inputs", on a pure YAML quoting change, twice. File it as a Bug under the initiative, with the log line, and merge once the required checks and the reviewer's PASS are in place. Record the decision in the PR.
