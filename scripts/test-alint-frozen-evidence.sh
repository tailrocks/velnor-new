#!/usr/bin/env bash

set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/alint-frozen-evidence-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"

cat > "$work/bin/bun" <<'EOF'
#!/usr/bin/env bash
if [ "${1:-}" = --version ]; then exit 1; fi
exit 0
EOF
chmod +x "$work/bin/bun"
output="$(PATH="$work/bin:$PATH" bash "$repo/scripts/run-alint-frozen-evidence.sh")"
if [[ "$output" != *"notice: skipping frozen-evidence checks because bun is not on PATH; follow up when velnor-gen supports tools for alint"* ]]; then
  echo "FAIL unavailable bun shim did not print the notice"
  exit 1
fi
echo "ok   unavailable_bun_shim_prints_notice_and_succeeds"

cat > "$work/bin/bun" <<'EOF'
#!/usr/bin/env bash
if [ "${1:-}" = --version ]; then exit 0; fi
exit 1
EOF
chmod +x "$work/bin/bun"
got=0
PATH="$work/bin:$PATH" bash "$repo/scripts/run-alint-frozen-evidence.sh" >/dev/null 2>&1 || got=$?
if [ "$got" -eq 0 ]; then
  echo "FAIL usable bun check failure succeeded"
  exit 1
fi
echo "ok   usable_bun_check_failure_fails"
