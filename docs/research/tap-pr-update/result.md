# Tap pull-request experiment

The preregistered first dispatch failed before GitHub created a workflow run. The request used `automerge=yes` as specified; GitHub returned HTTP 422 and reported that `yes` was not in the allowed values for `automerge`. The workflow file on `main` lists `yes` and `no` as its options. This discrepancy stopped the experiment before measurements 3–7, which are recorded as `not_run`.

No proposal pull request or probe run was created. Cleanup removed the experiment ruleset and branch and restored `allow_auto_merge`; the before and after settings projections match.

Plan: [preregistered experiment plan](plan.md). No probe run or proposal pull request exists.

Failed predicate: measurement 2, dispatch contract. No run was accepted, so the experiment cannot establish any later predicate. Correcting or rerunning the lab workflow is outside this task's approved scope.

Verdict: FAIL
