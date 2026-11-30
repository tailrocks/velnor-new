#!/bin/bash
O=$HOME/velnor-pressure.tsv; PS=$(sysctl -n hw.pagesize)
printf 'utc\tpagesize\tcpu_idle_pct\tpageins\tpageouts\tswapins\tswapouts\tload1\tlock_owner\n' > "$O"
val(){ awk -v k="$1" 'index($0,k)==1{v=$NF; gsub(/\./,"",v); print v}' <<<"$2"; }
for i in $(seq 1 60); do
  v=$(vm_stat)
  idle=$(top -l 2 -n 0 -s 1 | awk '/CPU usage/{x=$7} END{gsub("%","",x);print x}')
  own=$(awk '{print $2}' "$HOME/.cache/velnor-heavy-lock.1/owner" 2>/dev/null)
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$(date -u +%TZ)" "$PS" "$idle" "$(val Pageins "$v")" "$(val Pageouts "$v")" "$(val Swapins "$v")" "$(val Swapouts "$v")" "$(sysctl -n vm.loadavg | awk '{print $2}')" "${own:-free}" >> "$O"
  sleep 58
done
