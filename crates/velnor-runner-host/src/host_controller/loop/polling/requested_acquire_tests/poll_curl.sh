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
case "$method $url" in
  "GET "*"/actions/runs/1"*)
    printf '%s200' '{"id":1,"event":"push","path":".github/workflows/ci.yml","head_branch":"main","head_sha":"1111111111111111111111111111111111111111","workflow_id":9,"run_attempt":1,"repository":{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}}'
    ;;
  "GET "*"/actions/workflows/9"*)
    printf '%s200' '{"id":9,"path":".github/workflows/ci.yml"}'
    ;;
  "GET "*"/queue"*)
    printf '%s200' '{"messageId":9,"messageType":"RunnerScaleSetJobMessages","body":"[{\"messageType\":\"JobAvailable\",\"runnerRequestId\":5,\"jobId\":\"job-5\",\"ownerName\":\"owner\",\"repositoryName\":\"repo\",\"jobWorkflowRef\":\"owner/repo/.github/workflows/ci.yml@refs/heads/main\",\"workflowRunId\":1,\"eventName\":\"push\"}]"}'
    ;;
  "DELETE "*"/queue/9"*)
    printf '204'
    ;;
  "POST "*"/acquirejobs"*)
    printf '%s200' '{"count":1,"value":[5]}'
    ;;
  *)
    printf '500'
    ;;
esac
