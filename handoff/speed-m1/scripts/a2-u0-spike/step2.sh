cd /Users/donbeave/Projects/tailrocks/velnor-wt-a2u0-10579
S=$(dirname "$0")
export SPIKE_OUT=$S/out SPIKE_TMP=$S/tmp GIT_OPTIONAL_LOCKS=0 MISE_TRUSTED_CONFIG_PATHS=$PWD
pol() { echo "pollution-$1: dotcache=$(find ${MBX_CACHE_DIR:-$HOME/.cache/mbx} -newer $S/mark 2>/dev/null | wc -l) library=$(find $HOME/Library/Caches/mbx -newer $S/mark 2>/dev/null | wc -l)"; }
date -u +%T
touch $S/mark; sleep 1
for tag in default ci; do
  mkdir -p $S/x-$tag; export SPIKE_TAG=arch-$tag; s=$(date +%s)
  cargo nextest run --profile $tag --archive-file $S/a.tar.zst --extract-to $S/x-$tag --workspace-remap $PWD -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -25
  echo "run_${tag} t=$(( $(date +%s)-s ))"; pol $tag
done
export SPIKE_TAG=plain; s=$(date +%s)
cargo nextest run --profile default -p velnor-ci --locked -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -25
echo "plain t=$(( $(date +%s)-s ))"; pol plain
BIN=$(readlink -f target/debug/velnor-ci); echo "stale-bin=$BIN"
mv "$BIN" "$BIN.away"
mkdir -p $S/x-stale; export SPIKE_TAG=arch-stale
cargo nextest run --profile ci --archive-file $S/a.tar.zst --extract-to $S/x-stale --workspace-remap $PWD -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -25
mv "$BIN.away" "$BIN"
mkdir -p $S/x-load; export SPIKE_TAG=load; s=$(date +%s)
cargo nextest run --profile ci --no-fail-fast --archive-file $S/a.tar.zst --extract-to $S/x-load --workspace-remap $PWD 2>&1 | grep -v "^        PASS\|^     Starting\|^        SLOW" | tail -60
echo "load t=$(( $(date +%s)-s ))"; pol load
date -u +%T
