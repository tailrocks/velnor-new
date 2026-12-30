#!/bin/sh
# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0
config=$(cat)
mode=${VELNOR_REQUESTED_ACQUIRE_MODE:-grant}
url=$(printf '%s\n' "$config" | sed -n 's/^url = "\(.*\)"$/\1/p')
path=$(printf '%s\n' "$config" | sed -n 's/^data-binary = "@\(.*\)"$/\1/p')
body=""
if [ -n "$path" ]; then
  body=$(cat "$path")
fi
if [ -n "$VELNOR_REQUESTED_ACQUIRE_LOG" ]; then
  printf '%s %s\n' "$url" "$body" >> "$VELNOR_REQUESTED_ACQUIRE_LOG"
fi
case "$mode" in
  grant)
    id=$(printf '%s' "$body" | tr -cd '0-9')
    printf '{"count":1,"value":[%s]}200' "$id"
    ;;
  empty)
    printf '{"count":0,"value":[]}200'
    ;;
  *)
    printf '429'
    ;;
esac
