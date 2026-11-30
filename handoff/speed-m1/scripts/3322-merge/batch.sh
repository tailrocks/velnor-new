cd /Users/donbeave/Projects/tailrocks/velnor-wt-3322-merge-2380
export MISE_TRUSTED_CONFIG_PATHS=/Users/donbeave/Projects/tailrocks/velnor-wt-3322-merge-2380
run() { if [ -n "$DRY" ]; then printf "%q " "$@"; echo; else "$@"; echo "rc=$? :: $*"; fi; }
NT=(cargo nextest run --locked -p velnor-runner --features test-support -E 'test(/lifecycle_abandon|lifecycle_cancel|run_cli_shutdown|redaction|lifecycle/)')
CK=(cargo check --locked -p velnor-runner)
CL=(cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings)
run "${NT[@]}"
run "${CK[@]}"
run "${CL[@]}"
