#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
workflow="${1:-$repo/.github/workflows/repository-checks.yml}"
work="$(mktemp -d "${TMPDIR:-/tmp}/helper-gates-queue.XXXXXX")"
trap 'rm -rf "$work"' EXIT

job_if() {
  awk '/^  helper-gates:/ {on = 1; next} on && /^  [a-z-]+:/ {exit} on && /^    if: / {sub(/^    if: /, ""); print; exit}' "$workflow"
}

fails=0
expect() {
  local name=$1 want=$2 got=$3
  if [ "$got" != "$want" ]; then
    echo "FAIL $name: expected $want, got $got"
    fails=$((fails + 1))
  else
    echo "ok   $name ($got)"
  fi
}

if [ -n "$(job_if | grep -F "github.event_name == 'merge_group'")" ]; then got=runs; else got=skipped; fi
expect "helper-gates is selected for the merge_group event" runs "$got"

git_in() { git -C "$work/repo" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
mkdir -p "$work/repo/crates/velnor-ci" "$work/repo/crates/velnor-gen/src"
git init -q "$work/repo"
printf 'version = "0.1.111"\n' > "$work/repo/crates/velnor-ci/Cargo.toml"
printf 'pub const SOURCES: () = ();\n' > "$work/repo/crates/velnor-gen/src/lib.rs"
git_in add -A
git_in commit -q -m base
git_in tag tools-v0.1.111
base=$(git_in rev-parse HEAD)
printf 'pub const MINIMUM_HELPER: (u32, u32, u32) = (0, 1, 112);\n' > "$work/repo/crates/velnor-gen/src/lib.rs"
git_in commit -q -am "queue entry with an unreleased gate"
printf 'pub const OTHER: () = ();\n' > "$work/repo/crates/velnor-gen/src/other.rs"
git_in add -A
git_in commit -q -m "later queue entry without a gate"

gate_check() { (cd "$work/repo" && bash "$repo/scripts/check-helper-gates.sh" "$base" >/dev/null 2>&1); }

if gate_check; then got=accepted; else got=rejected; fi
expect "an unreleased gate passes at queue time" accepted "$got"
git_in tag tools-v0.1.112 "$base"
if gate_check; then got=accepted; else got=rejected; fi
expect "a gate released between PR CI and the queue is rejected whichever entry added it" rejected "$got"

git_pre() { git -C "$work/pretargeted" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
mkdir -p "$work/pretargeted/crates/velnor-ci" "$work/pretargeted/crates/velnor-gen/src"
git init -q "$work/pretargeted"
printf 'version = "0.1.110"\n' > "$work/pretargeted/crates/velnor-ci/Cargo.toml"
printf 'pub const BASE: () = ();\n' > "$work/pretargeted/crates/velnor-gen/src/pre.rs"
git_pre add -A
git_pre commit -q -m base
git_pre tag tools-v0.1.110
printf 'pub const PRE_GATE: (u32, u32, u32) = (0, 1, 112);\n' >> "$work/pretargeted/crates/velnor-gen/src/pre.rs"
git_pre commit -q -am "pre-target 0.1.112 gate before 0.1.111"
pre_sha=$(git_pre rev-parse HEAD)
printf 'pub const DIFFERENT_GATE: (u32, u32, u32) = (0, 1, 112);\n' >> "$work/pretargeted/crates/velnor-gen/src/pre.rs"
git_pre commit -q -am "add a different gate at 0.1.112 in the same file"
different_sha=$(git_pre rev-parse HEAD)
printf 'pub const OLD_GATE: (u32, u32, u32) = (0, 1, 110);\n' >> "$work/pretargeted/crates/velnor-gen/src/pre.rs"
git_pre commit -q -am "add a gate at 0.1.110"
old_sha=$(git_pre rev-parse HEAD)
printf 'pub const UNRELATED: () = ();\n' > "$work/pretargeted/crates/velnor-gen/src/unrelated.rs"
git_pre add -A
git_pre commit -q -m "unrelated commit in 0.1.111"
other_sha=$(git_pre rev-parse HEAD)
printf 'version = "0.1.111"\n' > "$work/pretargeted/crates/velnor-ci/Cargo.toml"
git_pre commit -q -am "prepare tools-v0.1.111"
prev_sha=$(git_pre rev-parse HEAD)
git_pre tag tools-v0.1.111

check_pre() { (cd "$work/pretargeted" && bash "$repo/scripts/check-helper-gates.sh" "$prev_sha" >/dev/null 2>&1); }
set_marker() {
  local sha=$1
  cat > "$work/pretargeted/crates/velnor-gen/src/pre.rs" <<EOF
pub const BASE: () = ();
// helper-gate: first in tools-v0.1.112 via $sha
pub const PRE_GATE: (u32, u32, u32) = (0, 1, 112);
EOF
}

printf 'version = "0.1.112"\n' > "$work/pretargeted/crates/velnor-ci/Cargo.toml"
set_marker "$pre_sha"
git_pre commit -q -am "bump 0.1.112 with pre-targeted gate marker"
if check_pre; then got=accepted; else got=rejected; fi
expect "pre-targeted 0.1.112 gate added before tools-v0.1.111 passes when 0.1.111 is below 0.1.112" accepted "$got"

cat > "$work/pretargeted/crates/velnor-gen/src/pre.rs" <<EOF
pub const BASE: () = ();
// helper-gate: first in tools-v0.1.112 via $pre_sha
pub const PRE_GATE: (u32,u32,u32)=(0,1,112);
EOF
git_pre commit -q --amend -am "reformat the marked gate after its introducing commit"
if check_pre; then got=accepted; else got=rejected; fi
expect "a marked gate reformatted after its introducing commit still passes" accepted "$got"

cat > "$work/pretargeted/crates/velnor-gen/src/pre.rs" <<EOF
pub const BASE: () = ();
// helper-gate: first in tools-v0.1.112 via $old_sha
pub const OLD_GATE: (u32, u32, u32) = (0, 1, 112);
EOF
git_pre commit -q --amend -am "bump an older gate to 0.1.112 and cite its 0.1.110 introduction"
if check_pre; then got=accepted; else got=rejected; fi
expect "marker citing the commit that introduced the gate at an older version is rejected" rejected "$got"

cat > "$work/pretargeted/crates/velnor-gen/src/pre.rs" <<EOF
pub const BASE: () = ();
// helper-gate: first in tools-v0.1.112 via $different_sha
pub const PRE_GATE: (u32, u32, u32) = (0, 1, 112);
EOF
git_pre commit -q --amend -am "marker cites different gate at matching version"
if check_pre; then got=accepted; else got=rejected; fi
expect "commit in previous release that introduced a different gate at the same version is rejected" rejected "$got"

set_marker "$other_sha"
git_pre commit -q --amend -am "marker names commit that did not add 0.1.112"
if check_pre; then got=accepted; else got=rejected; fi
expect "commit in previous release that did not introduce the gate version is rejected" rejected "$got"

set_marker "$prev_sha"
git_pre commit -q --amend -am "marker names previous release tag commit itself"
if check_pre; then got=accepted; else got=rejected; fi
expect "marker naming previous release commit itself is rejected" rejected "$got"

git_pre reset --hard -q "$prev_sha"
git_pre tag -d tools-v0.1.111 >/dev/null
printf 'version = "0.1.112"\n' > "$work/pretargeted/crates/velnor-ci/Cargo.toml"
git_pre commit -q --amend -am "previous release already at 0.1.112"
prev_sha=$(git_pre rev-parse HEAD)
git_pre tag tools-v0.1.111
set_marker "$pre_sha"
git_pre commit -q -am "attempt 0.1.112 gate when previous release manifest is already 0.1.112"
if check_pre; then got=accepted; else got=rejected; fi
expect "previous release manifest not below gate version is rejected" rejected "$got"

git_pre reset --hard -q "$prev_sha"
git_pre tag -d tools-v0.1.111 >/dev/null
printf 'version = "0.1.111"\n' > "$work/pretargeted/crates/velnor-ci/Cargo.toml"
printf 'pub const AT_PREV: (u32, u32, u32) = (0, 1, 112);\n' > "$work/pretargeted/crates/velnor-gen/src/at_prev.rs"
git_pre add -A
git_pre commit -q --amend -am "tools-v0.1.111 also adds 0.1.112 gate"
prev_sha=$(git_pre rev-parse HEAD)
git_pre tag tools-v0.1.111
printf 'version = "0.1.112"\n' > "$work/pretargeted/crates/velnor-ci/Cargo.toml"
cat > "$work/pretargeted/crates/velnor-gen/src/at_prev.rs" <<EOF
// helper-gate: first in tools-v0.1.112 via $prev_sha
pub const AT_PREV: (u32, u32, u32) = (0, 1, 112);
EOF
git_pre commit -q -am "attempt marker pointing at previous tag commit that touched the file"
if check_pre; then got=accepted; else got=rejected; fi
expect "marker naming previous release commit itself is rejected even when it introduced the gate" rejected "$got"


# inline markers: the comment delimiter that carries the marker must not leak into the gate identity
git_inl() { git -C "$work/inline" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
mkdir -p "$work/inline/crates/velnor-ci" "$work/inline/crates/velnor-gen/src"
git init -q "$work/inline"
printf 'version = "0.1.110"\n' > "$work/inline/crates/velnor-ci/Cargo.toml"
printf 'pub const BASE: () = ();\n' > "$work/inline/crates/velnor-gen/src/base.rs"
git_inl add -A; git_inl commit -q -m base; git_inl tag tools-v0.1.110
inline_base=$(git_inl rev-parse HEAD)
printf 'pub const SLASH_GATE: (u32, u32, u32) = (0, 1, 112);\n' > "$work/inline/crates/velnor-gen/src/slash.rs"
printf 'pub const BLOCK_GATE: (u32, u32, u32) = (0, 1, 112);\n' > "$work/inline/crates/velnor-gen/src/block.rs"
git_inl add -A; git_inl commit -q -m "pre-target 0.1.112 gates before 0.1.111"
inline_pre=$(git_inl rev-parse HEAD)
printf 'version = "0.1.111"\n' > "$work/inline/crates/velnor-ci/Cargo.toml"
git_inl commit -q -am "prepare tools-v0.1.111"
inline_prev=$(git_inl rev-parse HEAD); git_inl tag tools-v0.1.111
printf 'version = "0.1.112"\n' > "$work/inline/crates/velnor-ci/Cargo.toml"
git_inl commit -q -am "bump 0.1.112"

check_inline() { (cd "$work/inline" && bash "$repo/scripts/check-helper-gates.sh" "$inline_prev" >/dev/null 2>&1); }
# each case sets the gate under test and neutralises the other file (a version-free line, so the tree scan ignores it),
# then amends the bump commit with -am so HEAD and the working tree agree
neutral="pub const NEUTRAL: () = ();"
inline_case() {
  printf '%s\n' "$1" > "$work/inline/crates/velnor-gen/src/slash.rs"
  printf '%s\n' "$2" > "$work/inline/crates/velnor-gen/src/block.rs"
  git_inl commit -q --amend -am "$3"
}

inline_case "pub const SLASH_GATE: (u32, u32, u32) = (0, 1, 112); // helper-gate: first in tools-v0.1.112 via $inline_pre" \
  "$neutral" "slash-style marker on a gate introduced before the previous release"
if check_inline; then got=accepted; else got=rejected; fi
expect "inline // marker on a gate introduced before the previous release passes" accepted "$got"

inline_case "$neutral" \
  "pub const BLOCK_GATE: (u32, u32, u32) = (0, 1, 112); /* helper-gate: first in tools-v0.1.112 via $inline_pre */" "block-style marker on a gate introduced before the previous release"
if check_inline; then got=accepted; else got=rejected; fi
expect "inline /* */ marker on a gate introduced before the previous release passes" accepted "$got"

inline_case "pub const SLASH_GATE: (u32, u32, u32) = (0, 1, 112); // helper-gate: first in tools-v0.1.112 via $inline_base" \
  "$neutral" "inline marker citing a commit that does not add the gate"
if check_inline; then got=accepted; else got=rejected; fi
expect "inline // marker citing a commit that does not add the gate is rejected" rejected "$got"

inline_case "pub const OTHER_GATE: (u32, u32, u32) = (0, 1, 112); // helper-gate: first in tools-v0.1.112 via $inline_pre" \
  "$neutral" "inline marker on a different gate expression than the cited commit added"
if check_inline; then got=accepted; else got=rejected; fi
expect "inline // marker whose gate expression differs from the cited commit is rejected" rejected "$got"

inline_case "pub const SLASH_GATE: (u32, u32, u32) = (0, 1, 112); // helper-gate: first in tools-v0.1.112 via $inline_pre // helper-gate: first in tools-v0.1.112 via $inline_pre" \
  "$neutral" "two inline markers on one line"
if check_inline; then got=accepted; else got=rejected; fi
expect "two markers on one line stays rejected" rejected "$got"

# identity fixtures: release 0.1.99, the introducing commit c, an unrelated commit u, release 0.1.100, prev 0.1.101.
# CSHA and USHA in later contents stand for c and u.
rg() { git -C "$rr_dir" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
range_repo() { # <dir> <introduced s.rs> <prev s.rs> <introduced o.rs>
  rr_dir=$1
  mkdir -p "$rr_dir/crates/velnor-ci" "$rr_dir/crates/velnor-gen/src"; git init -q "$rr_dir"
  printf 'version = "0.1.99"\n' > "$rr_dir/crates/velnor-ci/Cargo.toml"
  printf 'pub const BASE: () = ();\n' > "$rr_dir/crates/velnor-gen/src/base.rs"
  rg add -A; rg commit -q -m r99; rg tag tools-v0.1.99
  printf '%s\n' "$2" > "$rr_dir/crates/velnor-gen/src/s.rs"; printf '%s\n' "$4" > "$rr_dir/crates/velnor-gen/src/o.rs"
  rg add -A; rg commit -q -m introduce; rr_c=$(rg rev-parse HEAD)
  printf 'unrelated\n' > "$rr_dir/NOTES.md"; rg add -A; rg commit -q -m unrelated; rr_u=$(rg rev-parse HEAD)
  printf 'version = "0.1.100"\n' > "$rr_dir/crates/velnor-ci/Cargo.toml"; rg commit -q -am r100; rg tag tools-v0.1.100
  printf 'version = "0.1.101"\n' > "$rr_dir/crates/velnor-ci/Cargo.toml"
  printf '%s\n' "${3//CSHA/$rr_c}" > "$rr_dir/crates/velnor-gen/src/s.rs"
  rg add -A; rg commit -q -m r101; rr_prev=$(rg rev-parse HEAD); rg tag tools-v0.1.101
}
rr_head() { # <contents of s.rs>
  local c=${1//CSHA/$rr_c}; c=${c//USHA/$rr_u}
  printf '%s\n' "$c" > "$rr_dir/crates/velnor-gen/src/s.rs"; rg add -A; rg commit -q -m head
}
verdict() { if (cd "$rr_dir" && bash "$repo/scripts/check-helper-gates.sh" "$rr_prev" >/dev/null 2>&1); then echo accepted; else echo rejected; fi; }

range_repo "$work/c1" "" "" ""
rr_head "pub const NEW_FEATURE_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via USHA"
expect "a new gate citing an unrelated in-range commit is rejected" rejected "$(verdict)"

range_repo "$work/c2" "" "" ""
rr_head "pub const NEW_FEATURE_HELPER: (u64, u64, u64) = (0, 1, 100);"
expect "a new gate with no marker is rejected (control)" rejected "$(verdict)"

range_repo "$work/c3" "pub const EXISTING_HELPER: (u64, u64, u64) = (0, 1, 100);" "// helper-gate: first in tools-v0.1.100 via CSHA
pub const EXISTING_HELPER: (u64, u64, u64) = (0, 1, 100);" ""
rr_head "// helper-gate: first in tools-v0.1.100 via CSHA
pub const NEW_FEATURE_HELPER: (u64, u64, u64) = (0, 1, 100);
pub const EXISTING_HELPER: (u64, u64, u64) = (0, 1, 100);"
expect "a new gate under an unchanged marker that cites another gate's commit is rejected" rejected "$(verdict)"

range_repo "$work/c4" "pub const A_HELPER: (u64, u64, u64) = (0, 1, 100);
pub const B_HELPER: (u64, u64, u64) = (0, 1, 100);" "pub const A_HELPER: (u64, u64, u64) = (0, 1, 100);" ""
rr_head "pub const A_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via CSHA
pub const B_HELPER: (u64, u64, u64) = (0, 1, 100);"
expect "an inline marker on A does not excuse an unmarked B re-added below it" rejected "$(verdict)"

range_repo "$work/c4b" "pub const A_HELPER: (u64, u64, u64) = (0, 1, 100);
pub const B_HELPER: (u64, u64, u64) = (0, 1, 100);" "pub const A_HELPER: (u64, u64, u64) = (0, 1, 100);
pub const B_HELPER: (u64, u64, u64) = (0, 1, 100);" ""
rr_head "pub const A_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via CSHA
pub const B_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via CSHA"
expect "each gate with its own inline marker citing the introducing commit is accepted (control)" accepted "$(verdict)"

range_repo "$work/c5" "pub const EXISTING_HELPER: (u64, u64, u64) = (0, 1, 100);" "pub const EXISTING_HELPER: (u64, u64, u64) = (0, 1, 100);" ""
rr_head "// helper-gate: first in tools-v0.1.100 via CSHA
pub const EXISTING_HELPER: (u64, u64, u64) = (0, 1, 100);"
expect "own-line marker citing the real introducing in-range commit is accepted (control)" accepted "$(verdict)"

range_repo "$work/c5b" "pub const X_HELPER: (u64,u64,u64)=(0,1,100);" "pub const X_HELPER: (u64,u64,u64)=(0,1,100);" ""
rr_head "pub(crate) const X_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via CSHA"
expect "reformatted gate with an inline marker citing its in-range introducing commit is accepted (control)" accepted "$(verdict)"

range_repo "$work/c5c" "pub const X1_HELPER: (u64,u64,u64)=(0,1,100);
pub const X2_HELPER: (u64,u64,u64)=(0,1,100);" "pub const X1_HELPER: (u64,u64,u64)=(0,1,100);
pub const X2_HELPER: (u64,u64,u64)=(0,1,100);" ""
rr_head "// helper-gate: first in tools-v0.1.100 via CSHA
pub(crate) const X1_HELPER: (u64, u64, u64) = (0, 1, 100);
pub(crate) const X2_HELPER: (u64, u64, u64) = (0, 1, 100); /* helper-gate: first in tools-v0.1.100 via CSHA */"
expect "own-line // and inline /* */ markers on reformatted gates are accepted (control)" accepted "$(verdict)"

range_repo "$work/c9" "pub const V_HELPER: (u64, u64, u64) = (0, 1, 50);" "pub const V_HELPER: (u64, u64, u64) = (0, 1, 50);" ""
rr_head "pub const V_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via CSHA"
expect "a marker citing a commit that adds the same expression at another version is rejected" rejected "$(verdict)"

range_repo "$work/c10" "pub const E_HELPER: (u64, u64, u64) = (0, 1, 100);" "// helper-gate: first in tools-v0.1.100 via CSHA
pub const E_HELPER: (u64, u64, u64) = (0, 1, 100);" ""
rr_head "pub const N_HELPER: (u64, u64, u64) = (0, 1, 100);
pub const E_HELPER: (u64, u64, u64) = (0, 1, 100);"
expect "removing a marker does not excuse an unmarked gate put in its place" rejected "$(verdict)"

range_repo "$work/c11" "" "" "pub const O_HELPER: (u64, u64, u64) = (0, 1, 100);"
rr_head "pub const O_HELPER: (u64, u64, u64) = (0, 1, 100); // helper-gate: first in tools-v0.1.100 via CSHA"
expect "a marker citing a commit that added the expression in another file is rejected" rejected "$(verdict)"

# pre-targeted gate (introduced before the previous release) whose line carries a backslash
bs_case() { # <dir> <gate line>: pre-target 0.1.112, own-line marker added in the bump
  local d=$1 line=$2 pre prev h=(git -C "$1" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false)
  mkdir -p "$d/crates/velnor-ci" "$d/crates/velnor-gen/src"; git init -q "$d"
  printf 'version = "0.1.110"\n' > "$d/crates/velnor-ci/Cargo.toml"; printf 'pub const BASE: () = ();\n' > "$d/crates/velnor-gen/src/base.rs"
  "${h[@]}" add -A; "${h[@]}" commit -q -m base; "${h[@]}" tag tools-v0.1.110
  printf '%s\n' "$line" > "$d/crates/velnor-gen/src/path.rs"; "${h[@]}" add -A; "${h[@]}" commit -q -m pre; pre=$("${h[@]}" rev-parse HEAD)
  printf 'version = "0.1.111"\n' > "$d/crates/velnor-ci/Cargo.toml"; "${h[@]}" commit -q -am prev; prev=$("${h[@]}" rev-parse HEAD); "${h[@]}" tag tools-v0.1.111
  printf 'version = "0.1.112"\n' > "$d/crates/velnor-ci/Cargo.toml"
  printf '// helper-gate: first in tools-v0.1.112 via %s\n%s\n' "$pre" "$line" > "$d/crates/velnor-gen/src/path.rs"
  "${h[@]}" commit -q -am bump
  if (cd "$d" && bash "$repo/scripts/check-helper-gates.sh" "$prev" >/dev/null 2>&1); then echo accepted; else echo rejected; fi
}
expect "a pre-targeted gate with a backslash in its line is accepted" accepted "$(bs_case "$work/c6" 'pub const PATH_HELPER: (u64, u64, u64) = (0, 1, 112); pub const PATH_SEP: &str = "\\";')"
expect "a pre-targeted gate with a slash in its line is accepted (control)" accepted "$(bs_case "$work/c7" 'pub const PATH_HELPER: (u64, u64, u64) = (0, 1, 112); pub const PATH_SEP: &str = "/";')"
[ "$fails" = 0 ]
