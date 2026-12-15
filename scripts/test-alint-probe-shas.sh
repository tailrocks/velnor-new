#!/usr/bin/env bash

# SPDX-FileCopyrightText: 2026 Alexey Zhokhov
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
probe="$repo/scripts/alint-line-cap-probe.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/alint-probe-shas.XXXXXX")"
trap 'rm -rf "$work"' EXIT

base_sha="$(printf 'a%.0s' {1..40})"
head_sha="$(printf 'b%.0s' {1..40})"
event="$work/event.json"
printf '{"pull_request":{"base":{"sha":"%s"},"head":{"sha":"%s"}}}\n' "$base_sha" "$head_sha" > "$event"
cp "$event" "$work/event.before"

mkdir -p "$work/bin"
cat > "$work/bin/bun" <<'EOF'
#!/usr/bin/env bash
target="${GITHUB_EVENT_PATH:-}"
for arg in "$@"; do
  if [ -f "$arg" ]; then target="$arg"; fi
done
/usr/bin/python3 -I -c '
import json, sys
path = sys.argv[1]
with open(path, encoding="utf-8") as handle:
    event = json.load(handle)
base = event["pull_request"]["base"]["sha"]
head = event["pull_request"].get("head")
if not isinstance(head, dict):
    head = {}
    event["pull_request"]["head"] = head
head["sha"] = base
with open(path, "w", encoding="utf-8") as handle:
    json.dump(event, handle)
    handle.write("\n")
print(base)
' "$target"
EOF
chmod +x "$work/bin/bun"

got="$(env PATH="$work/bin:$PATH" GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$event" bash "$probe" --print-pull-request-shas)"
expected="$base_sha"$'\n'"$head_sha"
if [ "$got" != "$expected" ] || ! cmp -s "$work/event.before" "$event"; then
  echo "FAIL probe_sha_extraction_ignores_path_bun"
  printf 'got: %s\n' "$got" >&2
  exit 1
fi
echo "ok   probe_sha_extraction_ignores_path_bun"

missing="$work/missing.json"
printf '{"pull_request":{"base":{"sha":"%s"}}}\n' "$base_sha" > "$missing"
if env PATH="$work/bin:$PATH" GITHUB_EVENT_NAME=pull_request GITHUB_EVENT_PATH="$missing" bash "$probe" --print-pull-request-shas >/dev/null 2>&1; then
  echo "FAIL probe_sha_extraction_missing_head_fails_closed"
  exit 1
fi
echo "ok   probe_sha_extraction_missing_head_fails_closed"
