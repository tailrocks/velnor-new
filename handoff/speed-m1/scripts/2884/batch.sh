#!/bin/bash
S=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/o2884-k7q2
W=/Users/donbeave/Projects/tailrocks/velnor-wt-2884-k7q2
mkdir -p "$S/out"

run() {
  if [ "${DRY:-0}" = 1 ]; then
    printf '%q ' "$@"
    printf '\n'
  else
    "$@"
  fi
}

cd "$W" || exit 1
export MISE_TRUSTED_CONFIG_PATHS="$W"

echo "== mise install"
run mise install
echo "rc_mise_install=$?"
run git checkout -- mise.lock
echo "rc_checkout_lock=$?"
run mbx doctor
echo "rc_mbx_doctor=$?"

echo "== runner install"
if [ "${DRY:-0}" = 1 ]; then
  printf '%q ' mise run velnor-runner:install
  printf '> %q\n' "$S/out/runner-install.txt"
else
  mise run velnor-runner:install > "$S/out/runner-install.txt" 2> "$S/out/runner-install.err"
  echo "rc_runner_install=$?"
fi

echo "== host build"
run cargo build --locked --release -p velnor-runner-cli --bin velnor-host
echo "rc_host_build=$?"

echo "== generator proof (linux arm64 container, copy of the repo)"
run docker run --rm --name o2884-gen --platform linux/arm64 \
  -v "$S/gen-bin/velnor-gen:/usr/local/bin/velnor-gen:ro" \
  -v "$S/repo-copy:/repo" \
  alpine:3 sh -c 'cd /repo && /usr/local/bin/velnor-gen --root /repo generate; echo gen_rc=$?'
echo "rc_docker=$?"
