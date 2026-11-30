#!/bin/bash
TR=/Users/donbeave/.local/share/mise/installs/cargo-https-github-com-tailrocks-taskrock/tag-v0.5.2/bin/taskrock
U=https://github.com/tailrocks/velnor-new/pull/$1
cd /Users/donbeave/Projects/tailrocks/velnor-new
for i in $(seq 1 40); do
  out=$($TR pr status $U 2>&1); rc=$?
  echo "$(date -u +%TZ) rc=$rc $(echo "$out" | head -1)"
  case $rc in
    0) if echo "$out" | head -1 | grep -q MERGED; then echo MERGED $1; exit 0; fi
       $TR pr merge $U 2>&1 | tail -5; ;;
  esac
  echo "$out" | grep -q 'blocker\] \(check_failed\|verdict_failed\|conflict\|draft\|closes_missing\|pr_not_open\|rounds_exhausted\|threads_human\)' && { echo "$out"; echo BLOCKED $1; exit 3; }
  sleep 180
done
echo TIMEOUT $1; exit 4
