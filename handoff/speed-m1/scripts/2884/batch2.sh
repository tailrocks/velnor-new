#!/bin/bash
S=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/o2884-k7q2
run() {
  if [ "${DRY:-0}" = 1 ]; then printf '%q ' "$@"; printf '\n'; else "$@"; fi
}
run docker run --rm --name o2884-gen --platform linux/arm64 \
  -v "$S/gen-bin/velnor-gen:/usr/local/bin/velnor-gen:ro" \
  -v "$S/repo-copy:/repo" \
  alpine:3 sh -c 'apk add --no-cache git >/dev/null 2>&1; git config --global --add safe.directory /repo; cd /repo && /usr/local/bin/velnor-gen --root /repo generate; echo gen_rc=$?'
echo "rc_docker=$?"
