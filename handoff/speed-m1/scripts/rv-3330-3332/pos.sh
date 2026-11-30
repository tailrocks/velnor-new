#!/bin/bash
P=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/rvw-83203
Q=$HOME/.cache/velnor-heavy-lock.q
n=0; until grep -q 'heavy-lock: acquired' $P/out-3330.log || [ $n -ge 16 ]; do sleep 10; n=$((n+1)); done
date -u +%T; echo "owner: $(cat $HOME/.cache/velnor-heavy-lock.1/owner 2>/dev/null)"; echo "prio: $(cat $HOME/.cache/velnor-heavy-lock.priority 2>/dev/null)"
i=0; for t in $(ls $Q | sort); do i=$((i+1)); l=$(cat $Q/$t); case "$l" in rv-3330|rv-3332) echo "pos $i/$(ls $Q | wc -l): $l";; esac; done
tail -2 $HOME/.cache/velnor-heavy-lock.journal | cut -c1-120
