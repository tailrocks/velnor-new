#!/bin/bash
P=$1; R=repos/tailrocks/velnor-new
read H NODE < <(gh api $R/pulls/$P --jq '"\(.head.sha) \(.node_id)"')
try() { until out=$(gh api graphql -f query='mutation($id:ID!,$h:GitObjectID!){enqueuePullRequest(input:{pullRequestId:$id,expectedHeadOid:$h}){mergeQueueEntry{state}}}' -f id=$NODE -f h=$H 2>&1); ! echo "$out" | grep -q "rate limit"; do sleep 90; done; echo "$out"; }
out=$(try)
if echo "$out" | grep -q "is expected"; then
  gh api -X DELETE $R/issues/$P/labels/ci:run >/dev/null; sleep 5; gh api -X POST $R/issues/$P/labels -f 'labels[]=ci:run' >/dev/null; sleep 45
  RID=$(gh api "$R/actions/runs?head_sha=$H&event=pull_request" --jq '[.workflow_runs[]|select(.name=="CI")]|sort_by(.created_at)|last|.id')
  until [ "$(gh api $R/actions/runs/$RID --jq .status)" = completed ]; do sleep 60; done
  c=$(gh api $R/actions/runs/$RID --jq .conclusion); echo "run $RID=$c"; [ "$c" = success ] || exit 3
  sleep 30; out=$(try)
fi
echo "$out" | grep -q mergeQueueEntry || exit 1
until [ "$(gh api $R/pulls/$P --jq .merged 2>/dev/null)" = true ]; do sleep 120
  q=$(gh api graphql -f query="{repository(owner:\"tailrocks\",name:\"velnor-new\"){pullRequest(number:$P){mergeQueueEntry{state}}}}" --jq '.data.repository.pullRequest.mergeQueueEntry' 2>/dev/null)
  [ "$q" = "null" ] && [ "$(gh api $R/pulls/$P --jq .merged)" != true ] && { echo DEQUEUED; exit 2; }
done; echo MERGED $P
