#!/bin/bash
set -u
CLASS="${HEAVY_CLASS:-heavy}"
case "$CLASS" in
  heavy|light) ;;
  *) echo "heavy-lock: unknown HEAVY_CLASS '$CLASS' (heavy|light)" >&2; exit 2 ;;
esac
HEAVY_BASE="${VELNOR_HEAVY_LOCK:-$HOME/.cache/velnor-heavy-lock}"
JOURNAL="$HEAVY_BASE.journal"
if [ "$CLASS" = light ]; then
  LOCK="$HOME/.cache/velnor-light-lock"
  SLOTS=1
  PRIO=/dev/null
  CLASS_TAG=$'\tclass=light'
else
  LOCK="$HEAVY_BASE"
  SLOTS="${VELNOR_HEAVY_SLOTS:-1}"
  PRIO="$LOCK.priority"
  CLASS_TAG=''
fi
Q="$LOCK.q"
# Preflight: runs before any queue directory, ticket or journal line is touched.
re_mbx='(^|[^A-Za-z_-])mbx cargo'
re_timeout='(^|[;&|[:space:]])timeout [0-9]+ .*heavy\.sh'
re_call='(^|[;&|([:space:]])(bash|sh)[[:space:]]+([^[:space:];&|]+\.sh)'
pf_fail(){ echo "heavy-lock: preflight refused: $1:$2: $3" >&2; exit 2; }
pf_check(){  # $1 = script, $2 = depth (0 = wrapped script, 1 = script it calls)
  local f=$1 depth=$2 err ln n=0 line path nested
  [ -r "$f" ] || pf_fail "$f" 0 "cannot read script"
  if ! err=$(bash -n "$f" 2>&1); then
    ln=$(printf '%s\n' "$err" | sed -n 's/^.*: line \([0-9][0-9]*\):.*$/\1/p' | head -n 1)
    pf_fail "$f" "${ln:-0}" "bash -n: $(printf '%s\n' "$err" | head -n 1)"
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    n=$((n+1))
    [[ $line =~ $re_mbx ]] && pf_fail "$f" "$n" "'mbx cargo' is not a command"
    [[ $line =~ $re_timeout ]] && pf_fail "$f" "$n" "'timeout N ... heavy.sh' nests a queue ticket"
    if [ "$depth" -eq 0 ] && [[ $line =~ $re_call ]]; then
      path=${BASH_REMATCH[3]}; path=${path//\"/}; path=${path//\'/}
      if [ -r "$path" ]; then nested=$path
      elif [ -r "$(dirname "$f")/$path" ]; then nested="$(dirname "$f")/$path"
      else pf_fail "$f" "$n" "cannot read called script $path"
      fi
      pf_check "$nested" 1
    fi
  done < "$f"
}
if [ "$CLASS" = light ]; then
  if [ "${1:-}" != cargo ] || [ "${2:-}" != check ]; then
    echo "heavy-lock: light lane admits only 'cargo check'" >&2; exit 2
  fi
  for a in "$@"; do
    case "$a" in
      --all-targets|--tests|--workspace) echo "heavy-lock: light lane refuses '$a'" >&2; exit 2 ;;
    esac
  done
  export CARGO_BUILD_JOBS=2
fi
case "${1:-}" in
  bash|sh) if [ -n "${2:-}" ] && [ "${2#-}" = "$2" ]; then pf_check "$2" 0; fi ;;
esac
mkdir -p "$Q"
label="${HEAVY_LABEL:-$(basename "$PWD")}"
now(){ date -u +%FT%TZ; }
log(){ printf '%s\t%s\tpid=%s\tpgid=%s\tlabel=%s%s\t%s\n' "$(now)" "$1" "$$" "$(ps -o pgid= -p $$ | tr -d ' ')" "$label" "$CLASS_TAG" "${2:-}" >> "$JOURNAL"; }
F="$LOCK.first"; mkdir -p "$F"; key=$(printf '%s' "$label" | tr -c 'A-Za-z0-9._-' '_')
[ -s "$F/$key" ] || printf '%s%06d\n' "$(date +%s)" $((RANDOM*30+RANDOM%30)) > "$F/$key"
ticket="$Q/$(cat "$F/$key").$$"
printf '%s\n' "$label" > "$ticket"
got=""
start=$(date -u +%s)
log request "cmd0=$(basename "${1:-}") fifo"
order(){
  local p; p=$(cat "$PRIO" 2>/dev/null)
  local live=()
  for t in $(ls "$Q" | sort); do
    kill -0 "${t##*.}" 2>/dev/null || { rm -f "$Q/$t"; continue; }
    live+=("$t")
  done
  if [ -n "$p" ]; then
    for t in "${live[@]}"; do grep -qx "$p" "$Q/$t" 2>/dev/null && echo "$Q/$t"; done
    for t in "${live[@]}"; do grep -qx "$p" "$Q/$t" 2>/dev/null || echo "$Q/$t"; done
  else
    for t in "${live[@]}"; do echo "$Q/$t"; done
  fi
}
while [ -z "$got" ]; do
  [ "$CLASS" = light ] || SLOTS=$(cat "$LOCK.slots" 2>/dev/null || echo "$SLOTS")
  if order | head -n "$SLOTS" | grep -qxF "$ticket"; then
    for i in $(seq 1 "$SLOTS"); do
      d="$LOCK.$i"
      if mkdir "$d" 2>/dev/null; then
        echo "$$ $label $(now) $(basename "${1:-}")" > "$d/owner"; got="$d"; break
      fi
      o=$(awk '{print $1}' "$d/owner" 2>/dev/null)
      if [ -n "$o" ] && ! kill -0 "$o" 2>/dev/null; then log reclaim "stale=$o slot=$i"; rm -rf "$d"; fi
    done
  fi
  [ -z "$got" ] && sleep 10
done
rm -f "$ticket" "$F/$key"
trap 'log release "slot=${got##*.} rc=${rc:-signal}"; rm -rf "$got"' EXIT
trap 'exit 143' INT TERM
log acquire "slot=${got##*.} waited=$(( $(date -u +%s) - start ))s"
echo "heavy-lock: acquired $got after $(( $(date -u +%s) - start ))s at $(now)" >&2
"$@"
rc=$?
echo "heavy-lock: released $got at $(now) rc=$rc" >&2
exit $rc
