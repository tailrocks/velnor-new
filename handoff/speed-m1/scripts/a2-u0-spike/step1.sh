set -u
cd /Users/donbeave/Projects/tailrocks/velnor-wt-a2u0-10579
S=$(dirname "$0")
export SPIKE_OUT=$S/out SPIKE_TMP=$S/tmp GIT_OPTIONAL_LOCKS=0 MISE_TRUSTED_CONFIG_PATHS=$PWD
date -u +%T; s=$(date +%s)
cargo nextest archive -p velnor-ci --locked --archive-file $S/a.tar.zst 2>&1 | tail -5; echo archive_rc=$? t=$(( $(date +%s)-s ))
touch $S/mark; sleep 1
for tag in default ci; do
  export SPIKE_TAG=arch-$tag; s=$(date +%s)
  cargo nextest run --profile $tag --archive-file $S/a.tar.zst --extract-to $S/x-$tag --workspace-remap $PWD -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -25; echo run_$tag_rc=$? t=$(( $(date +%s)-s ))
  echo "pollution-$tag: dotcache=$(find ${MBX_CACHE_DIR:-$HOME/.cache/mbx} -newer $S/mark 2>/dev/null | wc -l) library=$(find $HOME/Library/Caches/mbx -newer $S/mark 2>/dev/null | wc -l)"
done
export SPIKE_TAG=plain; s=$(date +%s)
cargo nextest run --profile default -p velnor-ci --locked -E 'test(/^lane_scope_spike::probes/)' --no-capture 2>&1 | tail -25; echo plain_rc=$? t=$(( $(date +%s)-s ))
echo "pollution-plain: dotcache=$(find ${MBX_CACHE_DIR:-$HOME/.cache/mbx} -newer $S/mark 2>/dev/null | wc -l) library=$(find $HOME/Library/Caches/mbx -newer $S/mark 2>/dev/null | wc -l)"
date -u +%T
