export MISE_TRUSTED_CONFIG_PATHS=$PWD
S=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/adm-w7q3
nx() { label=$1; shift; cargo nextest run --locked "$@" >$S/$label.log 2>&1; rc=$?; echo "$label rc=$rc"; grep -E "^\s*(Summary|FAIL|SIGABRT|TIMEOUT)" $S/$label.log | sort -u | head -12; }
brk() { file=$1; from=$2; to=$3; sed -i '' "s|$from|$to|" "$file"; git diff --stat -- "$file" | tail -1; }
