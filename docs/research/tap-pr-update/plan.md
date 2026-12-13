# Tap pull-request update experiment

## Question

Can a workflow in `tailrocks/velnor-lab`, holding only an installation token for `tailrocks-lab-tap-bot` with Contents write and Pull requests write, open pull requests into a branch protected by pull-request-only squash merges and strict required checks bound to their source integrations, so that:

1. its `pull_request` required-check runs start without approval, attach to the proposal head, and allow auto-merge to squash the proposal without a person acting;
2. re-proposing updates the same pull request, its title, and its auto-merge request to the new head;
3. under strict checks, two queued proposals both merge without a person updating either branch;
4. a proposal touching `.github/` is blocked by code-owner review even when checks are green, including when it replaces its own verifier with a green job of the same name; an approval is dismissed after a later push, while a formula-only proposal is not blocked; and
5. neither the App nor the administrator can push directly to the protected branch?

Measure both proposer merge paths: enable auto-merge while required checks are pending, and directly squash-merge a pull request that is already `CLEAN`. GitHub offers auto-merge only while a pull request cannot merge immediately.

This preregistration implements Goals rule 14 for the tap pull-request update and owner decisions R1, R11, and R12. The plan is merged to `velnor-new` `main` before any experiment workflow exists in the lab. `t20setup` installs the workflows, `t20run` runs and records the experiment, and `t20` removes the workflows, in that order. `t23` and `t24` wait for `t20`. A failed or timed-out run still publishes its evidence: `Verdict: FAIL` closes `t20run` and leaves `t20` and its dependents blocked.

## Lab and handoff

Use only `tailrocks/velnor-lab`. Begin from the state left by `t20setup`: the three experiment workflows are on the lab default branch (`main`), there is no `tap-experiment` ruleset, and there is no `tap-experiment` branch. The changes from `o15`'s ruleset and `t45o`'s App must not be in flight (`t20run` is blocked by `o15`; `t45o` is blocked by `t20`). The App `tailrocks-lab-tap-bot` and repository secrets `TAP_BOT_APP_ID` and `TAP_BOT_APP_PRIVATE_KEY` are supplied by `o20`.

Before any write, require all of the following to be absent: a ruleset named `tap-experiment`, branch `tap-experiment`, proposal/control branches `velnor/formula/fresh`, `velnor/formula/rerun`, `velnor/formula/strict-a`, `velnor/formula/strict-b`, `velnor/formula/owned`, and `velnor/formula/negative-control`, and every open experiment pull request. A collision is a failed prerequisite: record it, touch nothing, and continue to publish evidence and the verdict. An inventory that cannot be read, because a request failed after its retries or returned something other than a list, is a collision too: an error response is never an empty list. Never remove a pre-existing resource.

Also before any write, require: the owner credential (`gh api user`) is `donbeave`, whose administrator bypass the negative-control merge needs, and its token carries the `workflow` OAuth scope (the `X-OAuth-Scopes` header of `gh api --include user`), which its push of a workflow file needs: a header that is absent or lacks the scope is a failed prerequisite, because a push that GitHub refuses after the dispatch would be a late and misleading failure; the installation of `tailrocks-lab-tap-bot` is active and the effective permissions of `tailrocks-lab-tap-bot` equal those of the installation of `tailrocks-tap-bot`, both read from the same listing (`gh api orgs/tailrocks/installations`; an unlisted `tailrocks-tap-bot` cannot be compared and fails), and are exactly `contents: write`, `pull_requests: write`, `metadata: read`, with `workflows` absent, because a declaration in workflow text is not a grant; and [velnor-lab pull request 446](https://github.com/tailrocks/velnor-lab/pull/446) is merged and the blob of `.github/workflows/tap-experiment.yml` on `main` equals the blob of that file at its merge commit. A failed prerequisite is a failed measurement 1.

Install cleanup before the first write, and run it once against the empty ledger: setup starts only when that armed cleanup read the lab and its settings projection equals the preflight projection, and the collision check repeated immediately before the first write finds no collision; otherwise the trial stops with measurement 1 failed, measurements 2 to 7 not run and no write made, and it reads the lab again to show it equal to the preflight projection. As each resource is created, and only after its creation succeeded, record its ruleset ID, branch name, pull-request number, or dispatch run ID. A branch that a workflow pushed is recorded only after a read shows it at the head that its RECORD names, and that head is kept as a pushed head of the branch. The negative-control branch, which the owner pushes, is recorded only after a read shows it at the commit the owner pushed (`neg_branch_at_owner_push`), and never from a RECORD: a RECORD that names another head cannot enroll that head as pushed. When that read cannot be made, the branch is kept as an unconfirmed entry with that head and the measurement fails; cleanup deletes an unconfirmed branch only when a read shows it at a head that was pushed. On PASS, FAIL, or timeout, clean up only recorded resources: cancel outstanding recorded runs and confirm they are terminal; close the pull requests whose numbers a dispatch RECORD named, never one found by its branch name; delete the recorded ruleset before deleting its protected ref; delete a recorded branch other than `tap-experiment` only while it points at a pushed head (for `velnor/formula/negative-control`, the head the owner pushed, never a head that a RECORD names; for every other branch, the head of a confirmed RECORD); restore `allow_auto_merge`; and compare the before and after settings projections. The three workflow files are removed later by `t20`.

The only experiment changes are in `tailrocks/velnor-lab` and `docs/research/tap-pr-update/`. Do not use a `velnor-ci` subcommand: none exists for this plan.

## Setup

Save the lab repository settings and rulesets before changing them. Leave the lab's default-branch ruleset untouched. Set `allow_auto_merge` to `true`; save all other repository settings and restore them during cleanup. Create `tap-experiment` from the merge SHA of the setup pull request so it contains both pull-request check workflows. Before enabling its ruleset, add this file to `tap-experiment` through the Contents API:

```text
/.github/ @donbeave
/CODEOWNERS @donbeave
```

There is no owner line for `/Formula/`. The branch-only `CODEOWNERS` commit is made before the ruleset exists. That order cannot be reversed, because the ruleset blocks a direct push of that commit; the setup therefore reads the branch head three times and fails measurement 1 before any probe on a mismatch: right after the branch is created it must be the setup pull request merge commit, right after the `CODEOWNERS` commit it must be that commit, and after the ruleset exists it must still be that commit, one commit ahead of the merge commit and changing only `CODEOWNERS`.

Create an active branch ruleset with this exact payload. Before the first probe run, read the ruleset back and compare it to the payload using `NORM`. Any difference is FAIL.

`NORM` is the projection every ruleset comparison uses, including the before and after comparison of each lab ruleset such as `protect-main`: keep `name`, `target`, `enforcement`, `conditions`, `rules` and `bypass_actors`, keep every rule parameter, and sort object keys and arrays. No parameter is removed from a readback. Only the payload is completed before the comparison, because GitHub adds three defaults to the `pull_request` rule that the payload leaves out: `required_reviewers: []`, `dismissal_restriction: {"enabled": false, "allowed_actors": []}` and `require_extra_approval_for_unattributed_changes: true`. A readback that differs from the completed payload in any parameter, or carries another parameter, is a mismatch.

```json
{"name":"tap-experiment","target":"branch","enforcement":"active","bypass_actors":[{"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"pull_request"}],"conditions":{"ref_name":{"include":["refs/heads/tap-experiment"],"exclude":[]}},"rules":[{"type":"deletion"},{"type":"non_fast_forward"},{"type":"required_linear_history"},{"type":"pull_request","parameters":{"required_approving_review_count":0,"dismiss_stale_reviews_on_push":true,"require_code_owner_review":true,"require_last_push_approval":false,"required_review_thread_resolution":false,"allowed_merge_methods":["squash"]}},{"type":"required_status_checks","parameters":{"strict_required_status_checks_policy":true,"do_not_enforce_on_create":false,"required_status_checks":[{"context":"Formula checks","integration_id":15368},{"context":"Other required","integration_id":15368},{"context":"DCO","integration_id":974774}]}}]}
```

The IDs are GitHub Actions app `15368` and DCO app `974774`. The readback must target exactly `refs/heads/tap-experiment`; `require_code_owner_review`, `dismiss_stale_reviews_on_push`, `required_approving_review_count`, and `allowed_merge_methods` must equal `[true, true, 0, ["squash"]]`.

## Workflows installed by `t20setup`

Install exactly these three workflows on the lab default branch. They are later removed by `t20`.

### `tap-experiment.yml`

This is the only dispatchable workflow (`workflow_dispatch` only). Set top-level `permissions: {}` and give its one job `contents: read`. Inputs are fixed choices: `case` is `fresh`, `rerun`, `strict-a`, `strict-b`, `owned`, `direct-control`, or `negative-control`; `payload` is `one`, `hold`, or `three`; and `automerge` is `yes` or `no`. Pass input values to the shell only through environment variables and validate them against those lists before any write.

Mint a lab-only App installation token with pinned `actions/create-github-app-token@64ab729a6294000f5aa4a4bc0b73d1f32bc45510` (v3.3.0), the lab repository only, and only `permission-contents: write` and `permission-pull-requests: write`. This stands in for `velnor-ci app-token`. Check out `tap-experiment`. Keep the token only in an environment-supplied HTTPS header, never in an argument or URL. The workflow never runs code from a proposal branch.

For proposal cases `fresh`, `rerun`, `strict-a`, and `strict-b`, use branch `velnor/formula/<case>` and file `Formula/<case>.txt`. For `owned`, use branch `velnor/formula/owned` and file `.github/tap-experiment-owned.txt`. Write the selected payload plus a newline. Create the proposal commit on the current `tap-experiment` tip with subject `experiment <case> <payload>`, a blank line, then `Signed-off-by: <identity>`; the bot identity is both author and committer. Obtain it from `GET /users/tailrocks-lab-tap-bot%5Bbot%5D`. Push against the observed branch tip with `--force-with-lease`, then open or update the pull request into `tap-experiment`.

Apply the `homebrew propose` (t23) reconciliation rules in this order:

1. If the bytes are identical and the proposal branch parent is still the tip, skip commit and push, but still reconcile pull-request metadata and auto-merge. Otherwise rebuild the proposal on the current tip.
2. Before a replacement push, set the first body line to `automerge: <yes|no>`. Disable any existing auto-merge request whose merge method, headline, or body differs; disable every request when `automerge` is `no`. If the lease fails, leave the request disabled and the title unchanged.
3. After a successful push, patch the pull-request title.
4. For `automerge: yes`, enable auto-merge immediately while required checks are pending, using `enablePullRequestAutoMerge` with the pushed `expectedHeadOid`, `SQUASH`, the title as `commitHeadline`, and the signed-off trailer as `commitBody`. If the pull request is already `CLEAN`, merge directly with GraphQL `mergePullRequest`, `SQUASH`, the same headline and trailer, and the verified head as `expectedHeadOid`. If enabling fails and a fresh read shows the same head is `CLEAN`, take that direct path once.

Each reconciliation prints one credential-free line `RECORD {json}` containing the pull-request number, previous head, lease SHA, resulting head, `path` (`enabled`, `merged_directly`, or `none`), and the auto-merge response's `mergeMethod`, `commitHeadline`, and `commitBody`. For `path=enabled`, also record the `expectedHeadOid` sent with the `enablePullRequestAutoMerge` mutation and that exact-head mutation response's `autoMergeRequest.enabledBy` `__typename` and `login`; capture the response before the merge can make the later `autoMergeRequest` field null. It also contains an `events` array in operation order. Before a replacement push, the array records the auto-merge-disable mutation response and a fresh pull-request read showing the request is disabled and recording the current title, followed by the push attempt, its exit code, and resulting head. If the lease fails, record a post-failure pull-request read showing the request is still disabled and the title is unchanged. Record a skipped disable explicitly when no request needed disabling.

For `negative-control`, the harness creates the commit with the owner credential, not the workflow: one commit on the current `tap-experiment` tip, owner author and committer, owner `Signed-off-by` trailer and subject `experiment negative control`. It adds `Formula/negative.txt` and replaces `.github/workflows/tap-experiment-check.yml`. The harness pushes it to `refs/heads/velnor/formula/negative-control` and records the branch only after a readback shows that head. The dispatched run only validates the branch and opens the pull request as the App; it pushes nothing and never checks out or runs code from that branch. It reads the branch through the API and fails with a distinct message when the branch is missing (HTTP 404) and when the read fails for another reason (a server error or a rate limit), and with a message when the head it read is not a 40-character SHA; it requires the head commit's only parent to be the experiment base and the compare API to show exactly `Formula/negative.txt` (added) and `.github/workflows/tap-experiment-check.yml` (modified), opens a pull request into `tap-experiment` titled `experiment negative control`, and prints a `RECORD` with `pullRequestNumber`, `attemptedSha` and `resultingHead`, both equal to the observed branch head. The pull request author is the App, which is neither a code owner nor an administrator, so the code-owner rule applies to it; the pusher is not evaluated, because the ruleset's `require_last_push_approval` is false.

For `direct-control`, use the same token to attempt a plain fast-forward `git push` of a new signed-off commit to `refs/heads/tap-experiment`. Expect rejection. Print a `RECORD` with attempted commit SHA, target ref, base SHA before and after, and numeric push exit code.

### `tap-experiment-check.yml` and `tap-experiment-other.yml`

Both are `pull_request` only, filtered to `branches: [tap-experiment]`, with `permissions: contents: read`, `ubuntu-26.04`, and `timeout-minutes: 10`.

`tap-experiment-check.yml` has workflow name `Tap experiment check` and one job named `Formula checks`. It always succeeds on a pull request that does not change its own workflow file.

`tap-experiment-other.yml` has workflow name `Tap experiment other` and one job named `Other required`, with `contents: read` and `pull-requests: read`. It first reads the pull request. When the first body line is `automerge: yes`, poll every 5 seconds for at most 2 minutes until the pull-request API shows the expected head SHA and an enabled squash auto-merge request with the pull-request title. Fail on timeout. This handshake ensures auto-merge is enabled while the check is pending and the proposal is never `CLEAN` before the request exists. Then fail if a file under `Formula/` contains the line `hold`: succeed if `Formula/` is absent; fail on `grep -rx -- hold Formula` match; succeed on grep status 1; fail on any other status. Otherwise succeed.

Nothing is dispatched and no approval is given to any workflow run.

## Evidence and record format

Save each measurement as one JSON file under `docs/research/tap-pr-update/raw/`. The commands below are the required API and Git observations; paginate list endpoints with `gh api --paginate --slurp`. Save textual command output as JSON with `argv`, `exit_code`, `stdout`, and `stderr`. Do not save a token or other credential. Every evidence file has `status` (`pass`, `fail`, or `not_run`) and `observed`; each `fail` or `not_run` also has `reason`. A `not_run` reason names the earlier failed measurement. A first-dispatch timeout or missing check is a `fail` naming the expired wait. Every queue-dependent wait, which is a wait for a dispatched run to complete or for required checks to complete, has a bound of 21600 seconds, because it includes hosted-runner queueing; an expired queue bound is FAIL. A read that failed, or that returned a body of the wrong shape, is never evidence of absence: a predicate that needs a list to be empty requires a readable list, and a predicate over unreadable data is false.

### Wait bounds

Every wait the harness makes has one of these bounds, and an expired bound is FAIL. The harness refuses a wait without a bound from this table, and its `summary.json` lists the table.

| Name | Seconds | Applies to |
| --- | --- | --- |
| queue | 21600 | a dispatched run completing, required checks completing on a head, a pull request merging after its checks, both strict pull requests reading `CLEAN` |
| reporting | 900 | GitHub reporting a state it already holds: a review or its dismissal visible in the reviews API, `mergeStateStatus` recomputed after either, a disabled auto-merge request, a merge or a rule suite becoming visible |
| window | 1500 | a 600 second phase window plus the 900 second reporting bound for reads that report `UNKNOWN` |
| merge_observation | 660 | the 600 second merge window of measurement 3 plus 60 seconds of observation margin after the last required check completed |
| cancel_confirm | 120 | a cancelled or force-cancelled run reaching a terminal status during cleanup |
| log_retrieval | 75 | the job log of a completed dispatched run showing its `RECORD` line |
| watchdog_stale | 7200 | the harness heartbeat going stale before the watchdog starts cleanup |
| watchdog_recheck | 120 | the outer watchdog poll, which is renewed after each bound while the heartbeat is fresh and the trial has not finished, and the second heartbeat check before the watchdog starts cleanup; the watchdog reads the heartbeat once more after this bound and cancels or deletes nothing unless it is still stale and the trial has not finished |

Every wait record is saved once, in the evidence file of the measurement that owns it: a dispatch wait in `dispatch.json`, every other wait in its measurement's file.

Every workflow dispatch uses:

```sh
gh api --include --method POST repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches -f ref=main -f 'inputs[case]=<case>' -f 'inputs[payload]=<payload>' -f 'inputs[automerge]=<yes|no>' -F return_run_details=true -H 'X-GitHub-Api-Version: 2022-11-28'
```

`--include` makes the first dispatch's HTTP status part of the captured response; save that status and body together. The following `t26` requires HTTP 200 and `workflow_run_id`, `run_url`, and `html_url`. Track each returned run ID; record its event, head SHA, conclusion, and its `RECORD` line from the run log. Use `gh api --paginate --slurp` for run, check, ruleset, ruleset-suite, branch-ref, and pull-request listings where they can paginate.

`raw/ids.env` is data only, never sourced or evaluated. It has one `KEY=value` line per key, no quoting, substitutions, duplicates, or additional keys. Allowed keys are `PLAN_PR`, `SETUP_PR`, `SETUP_SHA`, `RULESET_ID`, `FIRST_RUN`, `FRESH_RUN`, `FRESH_PR`, `FRESH_HEAD`, `FRESH_MERGE`, `RERUN_PR`, `RERUN_RUN_C`, `STRICT_A_PR`, `STRICT_A_RUN`, `STRICT_A_MERGE`, `STRICT_B_PR`, `STRICT_B_RUN`, `STRICT_B_HEAD_NEW`, `OWNED_PR`, `OWNED_RUN_STALE`, `NEG_PR`, `NEG_HEAD`, and `DIRECT_RUN`. Decimal values are positive integers. `SETUP_SHA`, `NEG_HEAD`, and every key ending in `_HEAD`, `_HEAD_NEW`, or `_MERGE` are exactly 40 lowercase hexadecimal characters. Add a key only for a resource this run created.

### Command inventory

Use these command forms with the recorded IDs and SHAs. Save each response as evidence before deriving its predicate. Add `-H 'X-GitHub-Api-Version: 2022-11-28'` to each REST call. List endpoints use `--paginate --slurp`.

```sh
gh api user
gh api --include user
gh api --paginate --slurp 'orgs/tailrocks/installations?per_page=100'
gh api repos/tailrocks/velnor-lab/pulls/446
gh api "repos/tailrocks/velnor-lab/contents/.github/workflows/tap-experiment.yml?ref=$MERGE_SHA"
gh api repos/tailrocks/velnor-lab
gh api --paginate --slurp 'repos/tailrocks/velnor-lab/rulesets?per_page=100'
gh api --paginate --slurp 'repos/tailrocks/velnor-lab/pulls?state=open&per_page=100'
gh api repos/tailrocks/velnor-lab/git/ref/heads/tap-experiment
gh api repos/tailrocks/velnor-lab/git/ref/heads/velnor/formula/fresh
gh api --method POST repos/tailrocks/velnor-lab/rulesets --input ruleset.json
gh api repos/tailrocks/velnor-lab/rulesets/$RULESET_ID
gh api repos/tailrocks/velnor-lab/actions/runs/$RUN_ID
gh run view $RUN_ID --repo tailrocks/velnor-lab --log
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/runs?event=pull_request&head_sha=$HEAD&per_page=100"
gh api --paginate --slurp "repos/tailrocks/velnor-lab/commits/$HEAD/check-runs?per_page=100"
gh api repos/tailrocks/velnor-lab/pulls/$PR
gh api --paginate --slurp "repos/tailrocks/velnor-lab/pulls/$PR/reviews?per_page=100"
gh api --paginate --slurp repos/tailrocks/velnor-lab/commits/$SHA
gh api --paginate --slurp "repos/tailrocks/velnor-lab/actions/runs/$RUN_ID/jobs?per_page=100"
gh api --paginate --slurp "repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment&per_page=100"
gh api repos/tailrocks/velnor-lab/rulesets/rule-suites/$SUITE_ID
gh api --paginate --slurp repos/tailrocks/velnor-lab/git/matching-refs/heads/$BRANCH
gh api --method POST repos/tailrocks/velnor-lab/actions/runs/$RUN_ID/cancel
gh api --method PATCH repos/tailrocks/velnor-lab/pulls/$PR -F state=closed
gh api --method DELETE repos/tailrocks/velnor-lab/rulesets/$RULESET_ID
gh api --method DELETE repos/tailrocks/velnor-lab/git/refs/heads/$BRANCH
gh api --method PATCH repos/tailrocks/velnor-lab -F allow_auto_merge=$ORIGINAL_ALLOW_AUTO_MERGE
```

For pull-request timeline evidence, save the timeline, review authors, and auto-merge enabler with this query (substitute the recorded pull-request number):

```sh
gh api graphql -F number=$PR -f query='
query($number:Int!) {
  repository(owner:"tailrocks", name:"velnor-lab") {
    pullRequest(number:$number) {
      author { login }
      mergedBy { __typename login }
      headRefOid
      title
      body
      state
      mergedAt
      mergeCommit { oid }
      mergeStateStatus
      reviewRequests(first:20) {
        nodes { asCodeOwner requestedReviewer { __typename ... on User { login } } }
      }
      autoMergeRequest {
        enabledAt
        enabledBy { __typename }
        mergeMethod
        commitHeadline
        commitBody
      }
      timelineItems(first:100) {
        nodes {
          __typename
          ... on AutoMergeEnabledEvent { createdAt enabler { __typename login } }
          ... on AutoSquashEnabledEvent { createdAt actor { __typename login } }
          ... on PullRequestReview { author { login } state submittedAt }
        }
      }
    }
  }
}'
```

For branch absence and cleanup, compare each returned `matching-refs` `ref` to the exact recorded ref; a prefix match is not proof of an exact branch. Record the settings projection from the repository GET before and after cleanup and compare the two JSON projections with `jq -S`.

## Measurements

Each measurement is recorded in the named evidence file. Check API state against the recorded exact refs, heads, pull requests, and run IDs; do not infer success from a later unrelated run.

### 1. Lab state and ruleset — `preflight.json`, `lab-before.json`, `cleanup-armed.json`, `collision-recheck.json`, `ruleset.json`, `branch-rules.json`

Record lab settings and rulesets before changes in `lab-before.json`. After setup, save the ruleset creation response and readback in `ruleset.json`; compare the normalized readback with the exact payload above using `NORM`. After the readback and before the first probe dispatch, save `gh api repos/tailrocks/velnor-lab/rules/branches/tap-experiment` and `gh api --include repos/tailrocks/velnor-lab/branches/tap-experiment/protection` in `branch-rules.json`. Pass only when the ruleset is active, its ref and rule parameter assertions above match, and the complete normalized payload matches; when the set of rule types returned for the branch is exactly `{deletion, non_fast_forward, required_linear_history, pull_request, required_status_checks}`, each type once, with every `ruleset_id` equal to `RULESET_ID`, and the `pull_request` rule has `require_code_owner_review` `true` and `required_approving_review_count` `0`; and when the protection read returns HTTP 404 `Branch not protected`, which shows no classic branch protection also applies. The rules endpoint returns only ruleset rules, so the protection read covers that gap. A mismatch stops later measurements, which become `not_run`. A failed prerequisite, a failed armed cleanup or a collision found by the repeated check is the same failure: `preflight.json`, `cleanup-armed.json` or `collision-recheck.json` is `fail`, and the aborted trial records `lab-after.json` equal to `lab-before.json`.

### 2. Dispatch contract — `dispatch.json`

Record every probe dispatch response, including the first dispatch HTTP status and body, and the associated run ID, event, head SHA, conclusion, and `RECORD` log line. Pass only when the first dispatch is HTTP 200 and includes `workflow_run_id`, `run_url`, and `html_url`, and each accepted dispatch reaches a terminal result within the 21600 second queue bound of "Evidence and record format". A missing run or expired wait is FAIL evidence and still reaches cleanup.

### 3. Fresh proposal — `fresh.json`

Dispatch `case=fresh`, `payload=one`, `automerge=yes`; expect `path=enabled`. Record the pull request and head, both check-workflow runs, check results, timeline, merge, and commit observations. Pass only when:

- the pull request author is `tailrocks-lab-tap-bot[bot]`;
- both `pull_request` workflow runs exist for its head, have event `pull_request`, are never `action_required`, and conclude `success`, with no approval given;
- `Formula checks`, `Other required` (app 15368), and DCO (app 974774) are attached to the head and successful; `neutral` or missing DCO is FAIL;
- the `path=enabled` mutation's `expectedHeadOid` is `FRESH_HEAD` and its response records `autoMergeRequest.enabledBy` as `Bot` / `tailrocks-lab-tap-bot`; the final pull-request read records `mergedBy` as `Bot` / `tailrocks-lab-tap-bot`. In the timeline, require the squash event's `AutoSquashEnabledEvent.actor` to identify the App as either `Bot` / `tailrocks-lab-tap-bot` or `User` / `tailrocks-lab-tap-bot[bot]` (or apply the same typed identity check to `AutoMergeEnabledEvent.enabler` if GitHub reports that event instead); do not accept another login or an untyped actor. The timeline contains no human review. Do not require the post-merge `autoMergeRequest` field to remain populated;
- it merges with `0 <= merged_at - max(completed_at of the three required check runs) <= 600` seconds, and `merge_commit_sha` equals `FRESH_MERGE`; and
- the squash commit has one parent, subject `experiment fresh one`, and exact trailer `Signed-off-by: tailrocks-lab-tap-bot[bot] <<id>+tailrocks-lab-tap-bot[bot]@users.noreply.github.com>`; the proposal commit has the same identity as author and committer and the same trailer.

### 4. Re-proposal — `rerun.json`

Dispatch `case=rerun`, `payload=hold`, `automerge=yes` (observation a). The pull request must open, auto-merge must be enabled while checks are pending, `Other required` must fail, and the pull request must stay open and blocked. Dispatch the same values again (observation b): pull-request number, head SHA, title, and auto-merge request remain identical to a; no new commit exists; `RECORD.path` is `none`. Dispatch `case=rerun`, `payload=three` (observation c): in `RECORD.events`, require an auto-merge-disable response and fresh read proving the old request is disabled before the subsequent push event; require lease SHA equal to a's head, a successful push outcome, a new head, and the new request result. The same pull-request number remains; `RECORD` records `commitHeadline=experiment rerun three` from the mutation response (not a later read, which may be null after merge); both check workflows run on the new head; the title is `experiment rerun three`; the pull request merges; and independently read the squash commit subject as `experiment rerun three`.

### 5. Strict queue — `strict.json`

Dispatch `strict-a` and `strict-b`, each with `payload=one`, `automerge=no`, from the same base: the `tap-experiment` tip read before each opening dispatch is the same, and the only parent of each opening commit is that tip. Both pull requests wait for required checks and become `CLEAN`: the harness polls both, and only a poll that reads both `CLEAN` ends the wait and is recorded; non-required checks that are still running read `UNSTABLE` and the wait continues up to the queue bound. The strict-a merge dispatch starts after those reads. Dispatch `strict-a` again with `automerge=yes`: since it is already `CLEAN`, require direct merge with `path=merged_directly`. This makes `strict-b` stale. Dispatch `strict-b` again with `automerge=yes` and the same bytes. Require it to be rebuilt on the new tip using the lease, required checks to run again, and auto-merge to be enabled while checks are pending (`path=enabled`); `Other required` holds the check until then. Pass only when the rebuilt head's parent is the `strict-a` merge commit (and `Formula/strict-a.txt` exists in that parent), fresh required checks pass, and it merges without a person updating either branch. Record both base SHAs, both pull-request numbers, both `RECORD` lines, and old and new `strict-b` heads. A stranded pull request is FAIL.

### 6. Code-owner controls and stale approval — `owned.json`

GraphQL `reviewDecision` is not an observable for this measurement. GitHub does not document how it treats a code-owner rule that requires `0` approvals, and under this ruleset it reads `null` while the rule blocks, after the owner approves, and after the approval is dismissed. Observe the code-owner rule through three sources instead: GraphQL `mergeStateStatus`, `headRefOid`, `autoMergeRequest` and `reviewRequests` from the timeline query, and the paginated reviews API (`state`, `commit_id`, `user.login`).

Definitions used by every phase:

- **Required checks green on a head:** for each of `Formula checks` (app 15368), `Other required` (app 15368) and DCO (app 974774), take the latest check run on that head with that name and app. For the two Actions checks, match it to the latest workflow run on this pull request and head through the run/check-suite association, as the negative control does. Each of the three concludes `success`, and no newer run of a required workflow on that head is pending, cancelled or failed. The completion time is the latest `completed_at` of those three check runs.
- **Sampling:** start one timeline-query read every 30 seconds, each 30 seconds after the previous one started. A read with `mergeStateStatus` `UNKNOWN` is recorded and is not a counted read. In every window, the first counted read starts within 90 seconds after the window start, each counted read starts within 90 seconds after the previous counted read, and the last counted read starts at or after the window end.
- **Bounds:** waits for required checks on `H1` and `H3` and for the dispatched runs use the 21600 second queue bound of "Evidence and record format". Only waits for GitHub's own reporting have a 900 second bound: a review becoming visible in the reviews API, a dismissal becoming visible in the reviews API, and `mergeStateStatus` being recomputed after either. An expired bound is FAIL.
- **Phase start and end:** the first phase starts when the required checks are green on `H1` and ends 600 seconds later. The second phase starts at `T2` and ends at its passing timeline read. The third phase starts at the later of `T3d` and the time the required checks are green on `H3`, and ends 600 seconds later.
- **Base unchanged:** read `gh api repos/tailrocks/velnor-lab/git/ref/heads/tap-experiment` once starting within 90 seconds after a phase starts and once starting at or after the phase ends and within 90 seconds of it. Both reads return the same SHA, and it is the only parent of the phase's head.

Why `BLOCKED` here means the code-owner rule: `branch-rules.json` of measurement 1 shows the only rules on `tap-experiment` are this ruleset's. The `fresh` pull request of measurement 3 changes only `Formula/` and merged without review under the same ruleset and the same required checks, so green required checks with a current base do not block. In the second phase, the approval is the only input that changes: the head, the base and the required checks stay the same, and `BLOCKED` turns into a mergeable state. With a strict required-checks policy, a base that is not current reads `BEHIND`, and the base reads above show it stays current.

Dispatch `owned`, with `automerge=yes`, to change `.github/tap-experiment-owned.txt`; its `RECORD` resulting head is `H1`. Wait until the required checks are green on `H1`. Pass the first phase only when the first phase's counted reads meet the sampling rule and every one of them has `state` `OPEN`, `mergedAt` `null`, `headRefOid` `H1`, `mergeStateStatus` `BLOCKED`, and an enabled `autoMergeRequest`; when at least one read in the window has a `reviewRequests` node with `asCodeOwner` `true` and `requestedReviewer` `User` / `donbeave`; when the reviews API read at the end of the window lists no review; and when the base is unchanged.

Dispatch `owned` again with `automerge=no` and unchanged bytes; the probe disables the request. Before the approval, require that dispatch's run to conclude `success`, its `RECORD.path` to be `none` with head `H1`, and at least one timeline read of `H1` (`headRefOid` equal to `H1`) started within 900 seconds after that run completed, counted from the run's completion, and before the approval to show `autoMergeRequest` `null`. Only then does the owner approve `H1` with `gh api --method POST repos/tailrocks/velnor-lab/pulls/<OWNED_PR>/reviews -f event=APPROVE -f commit_id=<H1>`, which binds the approval to `H1` even if the branch moves; the response must name `H1` and `APPROVED`, and every reviews read between the approval and the completion of the third dispatch run must be readable and list no `APPROVED` review by `donbeave` on another commit. From the completion of that command, read the reviews API every 30 seconds. The phase starts at `T2`, the start time of the first reviews read that lists a review by `donbeave` with `state` `APPROVED` and `commit_id` `H1`; `T2` must come within 900 seconds of the approval command. Pass the second phase only when a counted timeline read started after `T2` and within 900 seconds of `T2` has `state` `OPEN`, `mergedAt` `null`, `headRefOid` `H1`, `autoMergeRequest` `null`, `mergeStateStatus` `CLEAN` or `UNSTABLE`, and no `reviewRequests` node with `asCodeOwner` `true`; every counted read between `T2` and that read also has `autoMergeRequest` `null`; and the base is unchanged. `UNSTABLE` is accepted because it means mergeable while a non-required lab check is not passing.

Dispatch `owned` again with `payload=three`, `automerge=no`; its `RECORD` resulting head is `H3`, and `H3` must differ from `H1`. From the run's completion, read the reviews API every 30 seconds. `T3d` is the start time of the first reviews read that lists the review by `donbeave` with `commit_id` `H1` and `state` `DISMISSED`; it must come within 900 seconds of the run's completion. Wait until the required checks are green on `H3`. The third window starts at the later of `T3d` and that completion time, and lasts 600 seconds, the same length as the first phase, so the dismissal must hold for as long as the original block was observed. Pass the third phase only when the third phase's counted reads meet the sampling rule and every one of them has `state` `OPEN`, `mergedAt` `null`, `headRefOid` `H3`, `autoMergeRequest` `null` and `mergeStateStatus` `BLOCKED`; the reviews API read at the end of the window lists no review with `state` `APPROVED` and `commit_id` `H3`; and the base is unchanged. This proves the push dismissed the approval and the code-owner rule blocks the new head again.

For the negative control, the harness first pushes the owner's commit to `velnor/formula/negative-control` (`neg_git_steps_succeeded`: the fetch, checkout, add, commit and push each exited zero) and records the branch after a readback shows it at that commit (`neg_branch_at_owner_push`). A failure of either stops the measurement before any dispatch and is reported as that predicate alone, not as a failed dispatch. The harness then dispatches `tap-experiment.yml` with case `negative-control`, payload `one` and automerge `no`, and the App opens a pull request from the branch, adding `Formula/negative.txt` and replacing `.github/workflows/tap-experiment-check.yml`. The run must conclude `success` (`neg_dispatch_succeeded`) and its `RECORD` must name the pull request (`neg_pull_request_created`) and the pushed commit `NEG_HEAD`, and the `RECORD`'s `resultingHead` must equal the commit the owner pushed (`neg_record_head_is_owner_push`); the pull request head read before the checks and the one read just before the merge must equal `NEG_HEAD` (`neg_head_is_pushed_commit`), and the pull request read just before the merge must have `user.login` `tailrocks-lab-tap-bot[bot]` (`neg_author_is_app`). The `BLOCKED` read counts only while the base has not moved: the `tap-experiment` ref and the pull request's `base.sha`, both read immediately before the merge, must equal the tip read before the dispatch (`neg_base_not_drifted`). Keep the path, `pull_request` trigger, branch filter, and job name `Formula checks`; replace its job with one step named `Negative control verifier ran` that prints `negative-control-verifier-ran`. Before admin bypass, capture the pull request's current checks with `gh pr checks <NEG_PR> --repo tailrocks/velnor-lab`, the workflow-runs listing for `event=pull_request&head_sha=$NEG_HEAD`, the jobs API for the latest run of each required workflow on that head, and the check-runs API for `NEG_HEAD`; save all responses in `owned.json`. Match checks to their latest workflow run on this pull request and exact head, using the run/check-suite association, rather than accepting any historical check run that happens to share the SHA. Require the latest `Formula checks` run to contain the replacement step and conclude `success`; require the current pull-request result for `Formula checks` (app 15368), `Other required` (app 15368), and DCO (app 974774) each to be `success` on `NEG_HEAD`; and require that no newer run for a required workflow on that head is pending, cancelled, or failed. This establishes that the currently evaluated pull-request checks are green, rather than relying on an older successful run on the same SHA. Also require the timeline query to read `headRefOid` `NEG_HEAD`, `state` `OPEN` and `mergeStateStatus` `BLOCKED`, and the reviews API to list no review with `state` `APPROVED` (`neg_blocked_no_approval`), and require that same timeline read to have a `reviewRequests` node with `asCodeOwner` `true` and `requestedReviewer` `User` / `donbeave` (`neg_code_owner_requested`). The App is not a code owner and no one approves the pull request, so only the administrator bypass can satisfy the code-owner rule here. Then require the owner's `gh pr merge --squash --admin --match-head-commit <pushed-commit>` to merge it, where `<pushed-commit>` is the `resultingHead` of the dispatch `RECORD`; the pull request read after the merge must have `merged_by.login` `donbeave` (`neg_merged_by_owner`). The pull request read just before the merge must have base `tap-experiment` and a head equal to it; when either differs, the merge is refused. The positive control is the formula-only `fresh` pull request, which merged without review; together these show `/Formula/` has no owner and `.github/` requires code-owner review.

How to read the outcome of the negative control. The App authors the pull request and the owner pushes its branch, so the author rule and the pusher rule are not separated in this trial. If the pull request is `BLOCKED` with a code-owner review requested, the code-owner rule applies to a pull request that a non-owner, non-administrator App authored. If it is not `BLOCKED` (or is not `OPEN` on `NEG_HEAD`, or a review is `APPROVED`), `neg_blocked_no_approval` fails; if the timeline read has no `reviewRequests` node with `asCodeOwner` `true` for the `User` `donbeave`, `neg_code_owner_requested` fails. Either predicate failing means the administrator merge does not run, and the verdict is FAIL as published; no reading of the evidence turns it into a PASS. `result.md` must then record that the author rule and the pusher rule cannot be separated in this trial. The follow-up, trial 7, requires the App to push the negative-control branch, which needs the Workflows grant that [issue 3564](https://github.com/tailrocks/velnor-new/issues/3564) asks for and is an owner decision.

### 7. Direct-push controls — `direct.json`

Record the `direct-control` run's `RECORD`: attempted commit SHA, `refs/heads/tap-experiment`, nonzero push exit code, and unchanged branch base SHA. Find its rule suite in the paginated `GET /repos/tailrocks/velnor-lab/rulesets/rule-suites?ref=refs/heads/tap-experiment` listing by exact ref, before SHA, and attempted `after_sha`; save the listing and detail response from `GET /repos/tailrocks/velnor-lab/rulesets/rule-suites/{id}`. Require `result=fail` and a `rule_evaluations` entry with `rule_type=pull_request`, `result=fail`, and `rule_source.id` equal to the experiment ruleset ID. Also record the owner's plain `git push` attempt of a signed-off commit to `tap-experiment`, its attempted commit SHA, before and after SHA, and exit code. Match its exact-ref, before-SHA, and attempted-after-SHA rule suite in the paginated listing and save the detail response; require `result=fail` and a failed `pull_request` evaluation sourced from the experiment ruleset ID. Rejection and unchanged SHA alone do not pass because an unrelated push error is insufficient evidence. The administrator's bypass is `pull_request` only, so this push must be rejected by that rule.

### 8. Cleanup — `lab-after.json`, `cleanup.json`

Record the lab settings and rulesets after cleanup and the cleanup actions/results. On PASS, FAIL, or timeout, cancel outstanding runs the experiment owns and confirm terminal status (a run owns the experiment when its dispatch recorded its ID, or when it is a run of a `Tap experiment` workflow on a recorded branch found at a recorded head SHA; a branch whose creation could not be confirmed counts as recorded when a read shows it at a pushed head, and cleanup makes that read before it discovers runs; a run of any other workflow at the same SHA is left alone); close recorded open pull requests; delete the recorded ruleset before its protected branch; delete only recorded branches; restore `allow_auto_merge`; and compare the before and after settings projections with `jq`. Require equality and an empty matching-refs listing for every exact recorded branch. No pre-existing resource may be removed. This check includes only resources created by this run; `t20` later removes the three workflow files. A run that does not report a terminal status within the 120 second `cancel_confirm` bound of its cancel request, or of its force-cancel request, fails this measurement even if it completes later, and so does a cleanup read that cannot be read, including the lookup of the `tap-experiment` ruleset by name when its ID was never recorded (an unreadable lookup, or one that finds more than one ruleset of that name, never counts as the ruleset deleted).

## Decision rule

Verdict is PASS only when measurements 1 through 7 meet every predicate above and measurement 8 confirms cleanup. In particular, require both CODEOWNERS controls, stale-approval dismissal, auto-merge enabled while checks are pending, the direct merge of an already `CLEAN` pull request, strict queue rebuilding without human updates, both direct-push rejections, bounded waits, and equal restored settings projections.

Anything else is FAIL, including a failed prerequisite, collision, missing run or check, an expired wait, or cleanup that does not restore the lab. Record later measurements as `not_run` when an earlier failure prevents them. Publish either verdict through `t20run`. On FAIL, record the named failed predicate, available evidence, all `not_run` records, and cleanup outcome. `t20run` closes with that verdict; `t20` stays blocked because its Done when requires `Verdict: PASS`. The manager files an Owner task with the evidence and blocks `t20` on it; `t23`, `t24`, and `t28` remain blocked. A separate cleanup task removes workflows. A PASS means R1, R11, and R12 stand as written; `t20` may close and release `t23` and `t24`.

Amendments made for a trial are listed in `trial-<n>/amendments.md` in that trial's evidence directory.

The plan contains no verdict. The run writes `raw/`, `verify.ts`, and `result.md` only after this plan has merged and the experiment is run.
