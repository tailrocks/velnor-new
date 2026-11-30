cd /Users/donbeave/Projects/tailrocks/velnor-wt-a2u0-10579
S=$(dirname "$0")
rm -rf $S/out $S/x-*; mkdir -p $S/out
export SPIKE_OUT=$S/out SPIKE_TMP=$S/tmp GIT_OPTIONAL_LOCKS=0 MISE_TRUSTED_CONFIG_PATHS=$PWD
pol() { echo "pollution-$1: dotcache=$(find ${MBX_CACHE_DIR:-$HOME/.cache/mbx} -newer $S/mark 2>/dev/null | wc -l) library=$(find $HOME/Library/Caches/mbx -newer $S/mark 2>/dev/null | wc -l)"; }
date -u +%T
cargo nextest archive -p velnor-ci --locked --archive-file $S/a.tar.zst 2>&1 | tail -3
touch $S/mark; sleep 1
for tag in default ci; do
  export SPIKE_TAG=arch-$tag; s=$(date +%s)
  cargo nextest run --profile $tag --archive-file $S/a.tar.zst --extract-to $S/x-$tag --workspace-remap $PWD -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -12
  echo "run_${tag} t=$(( $(date +%s)-s ))"; pol $tag
done
BIN=$(readlink -f target/debug/velnor-ci); echo "stale-bin=$BIN"
mv "$BIN" "$BIN.away"
export SPIKE_TAG=arch-stale
cargo nextest run --profile ci --archive-file $S/a.tar.zst --extract-to $S/x-stale --workspace-remap $PWD -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -12
mv "$BIN.away" "$BIN"
ls "$BIN"
date -u +%T
