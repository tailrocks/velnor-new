#!/usr/bin/env bash

set -uo pipefail

if bun --version >/dev/null 2>&1; then
  bun test scripts/check-frozen-evidence.test.ts || exit 1
  bun run scripts/check-frozen-evidence.ts || exit 1
else
  echo "notice: skipping frozen-evidence checks because bun is not on PATH; follow up when velnor-gen supports tools for alint"
fi
