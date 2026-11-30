#!/bin/bash
set -Eeuo pipefail
umask 077
D=${TRIAL_SCRATCH:?set a private trial scratch directory}
R=${TRIAL_CHECKOUT:?set the claimed trial checkout}
S=${TRIAL_START_RECEIPT:?set a private startup receipt path}
H='X-GitHub-Api-Version: 2022-11-28'
cd "$R"
api() { gh api "$@" -H "$H"; }
cap() {
 name=$1; shift
 set +e
 "$@" > "$D/$name.stdout" 2> "$D/$name.stderr"
 rc=$?
 set -e
 jq -n --argjson argv "$(printf '%s\n' "$@" | jq -R . | jq -s .)" --argjson exit_code "$rc" --rawfile stdout "$D/$name.stdout" --rawfile stderr "$D/$name.stderr" '{argv:$argv,exit_code:$exit_code,stdout:$stdout,stderr:$stderr}' > "$D/$name.receipt"
 return "$rc"
}
cleanup() {
 trap - EXIT INT TERM
 set +e
 test -f "$D/setup-started" || return 0
 date -u '+%FT%TZ cleanup started' >> "$S"
 if test -f "$D/runs"; then while read -r id; do
   test -n "$id" || continue
   api "repos/tailrocks/velnor-lab/actions/runs/$id" > "$D/run-final-$id.json"
   if test "$(jq -r .status "$D/run-final-$id.json")" != completed; then api --method POST "repos/tailrocks/velnor-lab/actions/runs/$id/cancel" > "$D/cancel-$id.out" 2> "$D/cancel-$id.err"; fi
   for i in $(seq 1 60); do api "repos/tailrocks/velnor-lab/actions/runs/$id" > "$D/run-final-$id.json" && test "$(jq -r .status "$D/run-final-$id.json")" = completed && break; sleep 5; done
 done < "$D/runs"; fi
 if test -f "$D/branches"; then while read -r b; do
  api --paginate --slurp 'repos/tailrocks/velnor-lab/pulls?state=open&per_page=100' > "$D/pulls-cleanup.json"
  jq -r --arg b "$b" '.[][] | select(.head.ref == $b and .base.ref == "tap-experiment") | .number' "$D/pulls-cleanup.json" | while read -r n; do printf '%s\n' "$n" >> "$D/prs-cleaned"; api --method PATCH "repos/tailrocks/velnor-lab/pulls/$n" -f state=closed > "$D/close-$n.json"; done
 done < "$D/branches"; fi
 if test -s "$D/ruleset-id"; then api --method DELETE "repos/tailrocks/velnor-lab/rulesets/$(cat "$D/ruleset-id")" > "$D/delete-ruleset.out" 2> "$D/delete-ruleset.err"; fi
 if test -f "$D/branches"; then while read -r b; do
  api --paginate --slurp "repos/tailrocks/velnor-lab/git/matching-refs/heads/$b" > "$D/refs-before-delete-$(basename "$b").json"
  if jq -e --arg r "refs/heads/$b" 'any(.[][]; .ref == $r)' "$D/refs-before-delete-$(basename "$b").json" >/dev/null; then api --method DELETE "repos/tailrocks/velnor-lab/git/refs/heads/$b" > "$D/delete-$(basename "$b").out" 2> "$D/delete-$(basename "$b").err"; fi
 done < "$D/branches"; fi
 if test -f "$D/branch-created"; then api --method DELETE repos/tailrocks/velnor-lab/git/refs/heads/tap-experiment > "$D/delete-experiment.out" 2> "$D/delete-experiment.err"; fi
 api --method PATCH repos/tailrocks/velnor-lab -F "allow_auto_merge=$(jq -r .allow_auto_merge "$D/before.stdout")" > "$D/restored.json" 2> "$D/restored.err"
 api repos/tailrocks/velnor-lab > "$D/after.json"
 api repos/tailrocks/velnor-lab/actions/permissions > "$D/actions-after.json"
 api --paginate --slurp 'repos/tailrocks/velnor-lab/rulesets?per_page=100' > "$D/rulesets-after.json"
 api --paginate --slurp 'repos/tailrocks/velnor-lab/git/matching-refs/heads/' > "$D/refs-after.json"
 date -u '+%FT%TZ cleanup ended' >> "$S"
 touch "$D/cleaned"
}
trap cleanup EXIT INT TERM
cap before api repos/tailrocks/velnor-lab
cap actions-before api repos/tailrocks/velnor-lab/actions/permissions
cap rulesets-before api --paginate --slurp 'repos/tailrocks/velnor-lab/rulesets?per_page=100'
cap pulls-before api --paginate --slurp 'repos/tailrocks/velnor-lab/pulls?state=open&per_page=100'
cap refs-before api --paginate --slurp 'repos/tailrocks/velnor-lab/git/matching-refs/heads/'
jq -e 'all(.[][]; .name != "tap-experiment")' "$D/rulesets-before.stdout" >/dev/null
jq -e 'all(.[][]; . as $p | $p.base.ref != "tap-experiment" and (["velnor/formula/fresh","velnor/formula/rerun","velnor/formula/strict-a","velnor/formula/strict-b","velnor/formula/owned","velnor/formula/negative-control"] | index($p.head.ref) | not))' "$D/pulls-before.stdout" >/dev/null
jq -e 'all(.[][]; .ref as $ref | (["refs/heads/tap-experiment","refs/heads/velnor/formula/fresh","refs/heads/velnor/formula/rerun","refs/heads/velnor/formula/strict-a","refs/heads/velnor/formula/strict-b","refs/heads/velnor/formula/owned","refs/heads/velnor/formula/negative-control"] | index($ref) | not))' "$D/refs-before.stdout" >/dev/null
for f in tap-experiment.yml tap-experiment-check.yml tap-experiment-other.yml; do cap "workflow-$f" api "repos/tailrocks/velnor-lab/contents/.github/workflows/$f?ref=main"; done
touch "$D/setup-started"
date -u '+%FT%TZ initial setup write: allow_auto_merge=true' > "$S"
cap patch api --method PATCH repos/tailrocks/velnor-lab -F allow_auto_merge=true
cap branch api --method POST repos/tailrocks/velnor-lab/git/refs -f ref=refs/heads/tap-experiment -f sha=5225112d5038a4b896c9d3d20deca59fd3c4fa20
touch "$D/branch-created"
printf '%s\n' 'branch=tap-experiment' >> "$S"
cap codeowners api --method PUT repos/tailrocks/velnor-lab/contents/CODEOWNERS -f message='experiment CODEOWNERS' -f branch=tap-experiment -f content=Ly5naXRodWIvIEBkb25iZWF2ZQovQ09ERU9XTkVSUyBAZG9uYmVhdmUK
jq '.payload // .observed.payload' docs/research/tap-pr-update/raw/ruleset.json > "$D/payload.json"
cap created api --method POST repos/tailrocks/velnor-lab/rulesets --input "$D/payload.json"
jq -r .id "$D/created.stdout" > "$D/ruleset-id"
printf 'ruleset_id=%s\n' "$(cat "$D/ruleset-id")" >> "$S"
cap readback api "repos/tailrocks/velnor-lab/rulesets/$(cat "$D/ruleset-id")"
jq -S 'del(.rules[]?.parameters.required_reviewers,.rules[]?.parameters.dismissal_restriction,.rules[]?.parameters.require_extra_approval_for_unattributed_changes) | {name,target,enforcement,bypass_actors,conditions,rules}' "$D/readback.stdout" > "$D/read-norm.json"
jq -S '{name,target,enforcement,bypass_actors,conditions,rules}' "$D/payload.json" > "$D/payload-norm.json"
cmp -s "$D/read-norm.json" "$D/payload-norm.json"
printf '%s\n' 'velnor/formula/fresh' >> "$D/branches"
cap dispatch api --include --method POST repos/tailrocks/velnor-lab/actions/workflows/tap-experiment.yml/dispatches -f ref=main -f 'inputs[case]=fresh' -f 'inputs[payload]=one' -f 'inputs[automerge]=yes' -F return_run_details=true
status=$(head -1 "$D/dispatch.stdout" | tr -d '\r')
sed '1,/^\r\{0,1\}$/d' "$D/dispatch.stdout" > "$D/dispatch-body.json"
id=$(jq -r '.workflow_run_id // empty' "$D/dispatch-body.json")
printf 'dispatch_status=%s\n' "$status" >> "$S"
if test -n "$id"; then printf '%s\n' "$id" >> "$D/runs"; printf 'first_run=%s\n' "$id" >> "$S"; fi
touch "$D/started"
for i in $(seq 1 1440); do test -f "$D/stop" && exit 0; sleep 5; done
