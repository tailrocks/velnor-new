cd /Users/donbeave/Projects/tailrocks/velnor-wt-2975-de3a1d; export MISE_TRUSTED_CONFIG_PATHS=$PWD
mise install; echo rc_install=$?; git checkout -- mise.lock; echo rc_lock=$?
mise exec -- mbx doctor; echo rc_doctor=$?
mise exec -- cargo check --locked -p velnor-runner-host -p velnor-runner-cli; echo rc_check=$?
mise exec -- cargo check --locked --all-targets --features test-support -p velnor-runner-host -p velnor-runner-cli; echo rc_check_tests=$?
mise exec -- cargo clippy --locked -p velnor-runner-host -p velnor-runner-cli --all-targets --features test-support -- -D warnings; echo rc_clippy=$?
mise exec -- cargo nextest run --locked -p velnor-runner-host --features test-support -E 'test(drain_wait) | test(disconnect) | test(doctor_probe)'; echo rc_nextest=$?
mise exec -- cargo run --locked -p velnor-gen -- --root . check; echo rc_gen=$?
