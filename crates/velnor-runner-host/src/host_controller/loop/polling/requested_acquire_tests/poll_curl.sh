#!/bin/sh
# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0
config=$(cat)
method=$(printf '%s\n' "$config" | sed -n 's/^request = "\(.*\)"$/\1/p')
url=$(printf '%s\n' "$config" | sed -n 's/^url = "\(.*\)"$/\1/p')
data=$(printf '%s\n' "$config" | sed -n 's/^data-binary = "@\(.*\)"$/\1/p')
body=""
if [ -n "$data" ]; then
  body=$(cat "$data")
fi
if [ -n "$VELNOR_REQUESTED_ACQUIRE_LOG" ]; then
  printf '%s %s %s\n' "$method" "$url" "$body" >> "$VELNOR_REQUESTED_ACQUIRE_LOG"
fi
fixture="$VELNOR_REQUESTED_ACQUIRE_FIXTURE"
count_file="$fixture/queue-count"
mid_file="$fixture/current-mid"
case "$method $url" in
  "GET "*"/actions/runs/1"*)
    printf '%s200' '{"id":1,"event":"push","path":".github/workflows/ci.yml","head_branch":"main","head_sha":"1111111111111111111111111111111111111111","workflow_id":9,"run_attempt":1,"repository":{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}}'
    ;;
  "GET "*"/actions/workflows/9"*)
    printf '%s200' '{"id":9,"path":".github/workflows/ci.yml"}'
    ;;
  "GET "*"/queue"*)
    index=0
    if [ -f "$count_file" ]; then
      index=$(cat "$count_file")
    fi
    remaining="${VELNOR_REQUESTED_ACQUIRE_MESSAGE_IDS:-9}"
    n=0
    while [ "$n" -lt "$index" ]; do
      case "$remaining" in
        *,*) remaining="${remaining#*,}" ;;
        *) remaining="" ;;
      esac
      n=$((n + 1))
    done
    mid="${remaining%%,*}"
    printf '%s\n' "$((index + 1))" > "$count_file"
    if [ -z "$mid" ]; then
      printf '%s500' '{}'
      exit 0
    fi
    printf '%s\n' "$mid" > "$mid_file"
    printf '%s200' "{\"messageId\":$mid,\"messageType\":\"RunnerScaleSetJobMessages\",\"body\":\"[{\\\"messageType\\\":\\\"JobAvailable\\\",\\\"runnerRequestId\\\":5,\\\"jobId\\\":\\\"job-5\\\",\\\"ownerName\\\":\\\"owner\\\",\\\"repositoryName\\\":\\\"repo\\\",\\\"jobWorkflowRef\\\":\\\"owner/repo/.github/workflows/ci.yml@refs/heads/main\\\",\\\"workflowRunId\\\":1,\\\"eventName\\\":\\\"push\\\"}]\"}"
    ;;
  "DELETE "*"/queue/"*)
    mid=$(cat "$mid_file" 2>/dev/null)
    case "$url" in
      *"/queue/$mid"|*"/queue/$mid?")
        printf '204'
        ;;
      *)
        printf '500'
        ;;
    esac
    ;;
  "POST "*"/acquirejobs"*)
    printf '%s200' '{"count":1,"value":[5]}'
    ;;
  *)
    printf '500'
    ;;
esac
