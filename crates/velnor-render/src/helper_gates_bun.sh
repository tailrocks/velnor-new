set -euo pipefail
fail() {
  printf 'helper gates: %s\n' "$1" >&2
  exit 1
}
fetch_branch() {
  git check-ref-format "refs/heads/$1" || fail "the base branch name is not a valid ref"
  git fetch --no-tags --force --quiet --depth=1 origin "+refs/heads/$1:refs/remotes/origin/$1" || fail "cannot fetch the base branch $1"
  printf 'refs/remotes/origin/%s' "$1"
}
case "$VELNOR_HELPER_GATES_EVENT" in
  schedule | workflow_dispatch)
    source=HEAD
    ;;
  local)
    [ -n "${VELNOR_HELPER_GATES_BASE:-}" ] || fail "a local run needs VELNOR_HELPER_GATES_BASE"
    source=$VELNOR_HELPER_GATES_BASE
    ;;
  pull_request)
    [ -n "$VELNOR_HELPER_GATES_BASE_REF" ] || fail "the pull request names no base branch"
    source=$(fetch_branch "$VELNOR_HELPER_GATES_BASE_REF")
    ;;
  merge_group)
    branch=${VELNOR_HELPER_GATES_MERGE_BASE_REF#refs/heads/}
    { [ "$branch" != "$VELNOR_HELPER_GATES_MERGE_BASE_REF" ] && [ -n "$branch" ]; } || fail "the merge group event has no base_ref"
    source=$(fetch_branch "$branch")
    ;;
  push)
    [[ "$VELNOR_HELPER_GATES_PUSH_BEFORE" =~ ^[0-9a-f]{40}$ ]] || fail "the push event has no before commit"
    if [[ "$VELNOR_HELPER_GATES_PUSH_BEFORE" =~ ^0+$ ]]; then
      source=HEAD
    else
      git fetch --no-tags --force --quiet --depth=1 origin "$VELNOR_HELPER_GATES_PUSH_BEFORE" || fail "cannot fetch the commit before the push"
      source=$VELNOR_HELPER_GATES_PUSH_BEFORE
    fi
    ;;
  *)
    fail "unsupported event $VELNOR_HELPER_GATES_EVENT"
    ;;
esac
commit=$(git rev-parse --verify -q "$source^{commit}") || fail "cannot resolve $source"
dir="$RUNNER_TEMP/helper-gates-bun"
rm -rf "$dir"
mkdir -p "$dir"
git show "$commit:mise.lock" > "$dir/mise.lock" || fail "$commit has no mise.lock"
version=$(awk '/^\[\[tools\.bun\]\]/ { inside = 1; next } /^\[/ { inside = 0 } inside && /^version[[:space:]]*=/ { gsub(/^version[[:space:]]*=[[:space:]]*"|"[[:space:]]*$/, ""); print }' "$dir/mise.lock")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "mise.lock at $commit must lock exactly one numeric Bun release"
printf '[tools]\nbun = "%s"\n' "$version" > "$dir/mise.toml"
: > "$dir/empty.toml"
isolated() {
  (
    cd "$dir"
    env -i PATH="$PATH" HOME="$HOME" TMPDIR="$RUNNER_TEMP" \
      MISE_CEILING_PATHS="$dir" MISE_TRUSTED_CONFIG_PATHS="$dir" \
      MISE_GLOBAL_CONFIG_FILE="$dir/empty.toml" MISE_SYSTEM_CONFIG_FILE="$dir/empty.toml" \
      MISE_LOCKED=1 MISE_YES=1 \
      mise --no-hooks "$@"
  )
}
isolated install "bun@$version" || fail "cannot install Bun $version from the mise.lock of $commit"
installed=$(isolated where "bun@$version") || fail "cannot locate Bun $version"
[ -x "$installed/bin/bun" ] || fail "Bun $version has no executable in $installed"
ln -s "$installed/bin/bun" "$dir/bun"
printf 'helper gates: Bun %s from the mise.lock of %s\n' "$version" "$commit"
