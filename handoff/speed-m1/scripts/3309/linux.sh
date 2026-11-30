set -u
C=/private/tmp/claude-501/-Users-donbeave-Projects-tailrocks-velnor-new/799ca61d-df49-4c8f-a3e5-b1d6dd23693d/scratchpad/fix-r2-34247/linux-copy
docker run --rm --name velnor-tls-3309-tmp -v $C:/src:ro rust:1.99.1 bash -c '
set -u
cp -r /src /work && cd /work
export PATH=/usr/local/cargo/bin:$PATH
rustup toolchain install 1.100.0 --profile minimal -c clippy >/dev/null 2>&1; echo toolchain=$?
curl -fsSL https://get.nexte.st/latest/linux-arm | tar xz -C /usr/local/cargo/bin; echo nextest-install=$?
F="-p velnor-runner --features test-support -E test(tls_handshake)"
cargo nextest run $F 2>&1 | grep -E "PASS|FAIL|Summary|^error"; echo green=${PIPESTATUS[0]}
cp crates/velnor-runner/src/tls.rs /tmp/tls.good
python3 - <<PY
p="crates/velnor-runner/src/tls.rs"
s=open(p).read()
s=s.replace("    let probed = openssl_probe::probe();\n    for directory in &probed.cert_dir {","    let probed = openssl_probe::probe();\n    let dirs = if std::env::var_os(SSL_CERT_FILE).is_some_and(|v| !v.is_empty()) { Vec::new() } else { probed.cert_dir.clone() };\n    for directory in &dirs {")
open(p,"w").write(s)
PY
echo "--- red: SSL_CERT_FILE replaces the dir roots"; cargo nextest run $F 2>&1 | grep -E "PASS|FAIL|Summary|^error"
cp /tmp/tls.good crates/velnor-runner/src/tls.rs
sed -i "s/std::env::var_os(SSL_CERT_FILE).filter(|path| !path.is_empty())/std::env::var_os(SSL_CERT_FILE)/" crates/velnor-runner/src/tls.rs
echo "--- red: empty filter removed"; cargo nextest run $F 2>&1 | grep -E "PASS|FAIL|Summary|^error"
cp /tmp/tls.good crates/velnor-runner/src/tls.rs
cargo clippy --locked -p velnor-runner --all-targets --features test-support -- -D warnings 2>&1 | tail -3; echo clippy=${PIPESTATUS[0]}
cargo check --locked -p velnor-runner 2>&1 | tail -2; echo check=${PIPESTATUS[0]}
'
echo docker=$?
