W=/Users/donbeave/Projects/tailrocks/.goals/rv-3298b-sonnet
cd $W
export MISE_TRUSTED_CONFIG_PATHS=$PWD
HOST=crates/velnor-runner-host
MOD=$HOST/src/rust_runner/mod.rs
ACL=$HOST/src/path_trust/acl.rs
NX="cargo nextest run --locked -p velnor-runner-host --features test-support --no-fail-fast"
echo "HEAD=$(git rev-parse HEAD) tree=$(git rev-parse HEAD^{tree})"
cargo --version; rustc --version
run_red() {
  label=$1; filter=$2; shift 2
  echo "##### $label"
  $NX "$@" -E "$filter" 2>&1 | grep -E "^\s*(PASS|FAIL|SIGABRT|TIMEOUT)|Summary|error(\[|:)|panicked|left:|right:|marker|executed|ran" | head -20
  echo "$label EXIT=${PIPESTATUS[0]}"
}
echo "##### BASELINE GREEN (orb_trust + acl units)"
$NX -E 'test(orb_trust) | test(a_plus_after_the_mode_bits_marks_an_acl_and_only_there)' 2>&1 | tail -12
echo "BASELINE EXIT=${PIPESTATUS[0]}"

perl -0pi -e 's/(\.find\(\|candidate\| is_executable_file\(candidate\)\))/$1\n        .and_then(|candidate| candidate.canonicalize().ok())/' $MOD
if git diff --quiet -- $MOD; then echo "M1 PATCH NOT APPLIED"; else git diff -U1 -- $MOD | grep '^[+-]' | grep -v '^+++\|^---'; run_red "M1 canonicalize restored" 'test(orb_trust)'; fi
git checkout -- $MOD

perl -0pi -e "s/marker == Some\(b'\+'\) \|\|/text.contains('+') ||/" $ACL
if git diff --quiet -- $ACL; then echo "M2 PATCH NOT APPLIED"; else git diff -U0 -- $ACL | grep '^[+-]' | grep -v '^+++\|^---'; run_red "M2 contains(plus)" 'test(a_plus_after_the_mode_bits_marks_an_acl_and_only_there)' --lib; fi
git checkout -- $ACL

perl -0pi -e "s/\&\& rustix::fs::accessat\(\s*rustix::fs::CWD,\s*path,\s*rustix::fs::Access::EXEC_OK,\s*rustix::fs::AtFlags::EACCESS,\s*\)\s*\.is_ok\(\)/\&\& std::os::unix::fs::PermissionsExt::mode(\&std::fs::metadata(path).unwrap().permissions()) \& 0o111 != 0/" $MOD
if git diff --quiet -- $MOD; then echo "M3 PATCH NOT APPLIED"; else git diff -U0 -- $MOD | grep '^[+-]' | grep -v '^+++\|^---'; run_red "M3 old mode-bit exec check" 'test(an_orb_this_user_cannot_execute_is_skipped_for_the_next_path_entry)'; fi
git checkout -- $MOD

perl -0pi -e 's/(crate::path_trust::untrusted_path\(path, rustix::process::geteuid\(\)\.as_raw\(\)\))\s*\.is_none\(\)/$1.is_none() || true/' $MOD
if git diff --quiet -- $MOD; then echo "M4 PATCH NOT APPLIED"; else git diff -U0 -- $MOD | grep '^[+-]' | grep -v '^+++\|^---'; run_red "M4 trust filter bypassed" 'test(an_orb_found_on_path_in_a_writable_directory_is_refused_by_the_launcher) | test(a_symlinked_orb_in_an_untrusted_directory_is_refused_even_when_its_target_is_trusted)'; fi
git checkout -- $MOD
echo "##### RESTORED STATUS"; git status --short
echo "##### GREEN NARROW"
$NX --test-threads 4 -E 'test(path_trust) | test(store) | test(orb)' 2>&1 | tail -12
echo "GREEN EXIT=${PIPESTATUS[0]}"
echo "##### NOFEATURE CHECK"
cargo check --locked -p velnor-runner-host 2>&1 | tail -5
echo "CHECK EXIT=${PIPESTATUS[0]}"
echo "##### CLIPPY"
cargo clippy --locked -p velnor-runner-host --all-targets --all-features -- -D warnings 2>&1 | tail -8
echo "CLIPPY EXIT=${PIPESTATUS[0]}"
git status --short
echo "BATCH DONE"
