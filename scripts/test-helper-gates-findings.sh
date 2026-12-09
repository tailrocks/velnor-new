#!/usr/bin/env bash
# Round-3 identity cases for scripts/check-helper-gates.sh (PR #3725, interrogate findings 1 to 5).
# Each case builds a scratch repository, runs the checker, and asserts its exit status.
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/helper-gates-findings.XXXXXX")"
trap 'rm -rf "$work"' EXIT
SRC=crates/velnor-rust/src
G=$SRC/gates.rs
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

R=""
g() { git -C "$R" -c user.name=t -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
newrepo() { R="$work/$1"; mkdir -p "$R/crates/velnor-ci" "$R/$SRC"; git init -q "$R"; }
ci() { mkdir -p "$R/crates/velnor-ci"; printf 'version = "0.1.%s"\n' "$1" > "$R/crates/velnor-ci/Cargo.toml"; }
put() { local f=$1; shift; mkdir -p "$(dirname "$R/$f")"; printf '%s\n' "$@" > "$R/$f"; }
commit() { g add -A; g commit -q -m "$1"; g rev-parse HEAD; }

# mkdiff <out> <path> <added line>...: a diff that only adds lines, with an exact hunk header
mkdiff() {
  local out=$1 f=$2
  shift 2
  {
    printf 'diff --git a/%s b/%s\n--- a/%s\n+++ b/%s\n@@ -0,0 +1,%d @@\n' "$f" "$f" "$f" "$f" "$#"
    printf '+%s\n' "$@"
  } > "$out"
}

# diffv <diff> <current>: accepted or rejected, run from inside the scratch repository
diffv() {
  if (cd "$R" && bash "$repo/scripts/check-helper-gates.sh" --diff "$1" --current "$2" >/dev/null 2>&1); then
    echo accepted
  else
    echo rejected
  fi
}

# diffn <diff> <current> <tag>: rejected naming the tag, or accepted; the output must name the computed tag
diffn() {
  local out rc=0
  out=$(cd "$R" && bash "$repo/scripts/check-helper-gates.sh" --diff "$1" --current "$2" 2>&1) || rc=$?
  if [ "$rc" -eq 0 ]; then
    echo accepted
  elif grep -q -- "$3" <<<"$out"; then
    echo "rejected naming $3"
  else
    echo "rejected without naming $3"
  fi
}

CH='pub const CHECKED_SAVES_HELPER: (u64, u64, u64) = (0, 1, 100);'
BR='pub const BINARY_RELEASE: (u64, u64, u64) = (0, 1, 100);'
NX='pub const NEXT_HELPER: (u64, u64, u64) = (0, 1, 112);'

# Repository A: 0.1.99 released, two 0.1.100 gates added by c1, 0.1.100 released, NEXT_HELPER added at 0.1.112 by c112.
newrepo a
ci 99
put "$G" 'pub const BASE: () = ();'
commit r99 >/dev/null
g tag tools-v0.1.99
put "$G" 'pub const BASE: () = ();' "$CH" "$BR"
c1=$(commit "add gates at 0.1.100")
ci 100
commit "release 0.1.100" >/dev/null
g tag tools-v0.1.100
ci 111
commit "release 0.1.111" >/dev/null
g tag tools-v0.1.111
put "$G" 'pub const BASE: () = ();' "$CH" "$BR" "$NX"
ci 112
c112=$(commit "add the 0.1.112 gate")

# Finding 1: a duplicate gate line is verified copy by copy, so a bogus second marker is refused.
mkdiff "$work/a1.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $c1" "$CH" \
  "// helper-gate: first in tools-v0.1.100 via 0000000000" "$CH"
expect "duplicate gate line with a bogus second marker is rejected" rejected "$(diffv "$work/a1.diff" 0.1.100)"

# Finding 1 control: one valid marker and an unmarked duplicate copy. Today an unmarked copy is not checked; the finding-1 fix must keep that.
mkdiff "$work/a2.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $c1" "$CH" "$CH"
expect "a valid marker plus an unmarked duplicate copy is accepted (control, unchanged from today)" accepted "$(diffv "$work/a2.diff" 0.1.100)"

# Finding 2: stacked markers on one gate are refused.
mkdiff "$work/a3.diff" "$G" "// helper-gate: first in tools-v0.1.100 via 0000000000" \
  "// helper-gate: first in tools-v0.1.100 via $c1" "$CH"
expect "stacked markers on one gate are rejected" rejected "$(diffv "$work/a3.diff" 0.1.100)"

# Finding 2: an own-line marker plus an inline marker on one gate are refused.
mkdiff "$work/a4.diff" "$G" "// helper-gate: first in tools-v0.1.100 via 0000000000" \
  "$CH // helper-gate: first in tools-v0.1.100 via $c1"
expect "own-line marker plus inline marker on one gate is rejected" rejected "$(diffv "$work/a4.diff" 0.1.100)"

# Finding 2 control: a lone bogus marker.
mkdiff "$work/a5.diff" "$G" "// helper-gate: first in tools-v0.1.100 via 0000000000" "$CH"
expect "a lone bogus marker is rejected (control)" rejected "$(diffv "$work/a5.diff" 0.1.100)"

# Finding 2 control: a lone valid marker.
mkdiff "$work/a6.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $c1" "$CH"
expect "a lone valid marker is accepted (control)" accepted "$(diffv "$work/a6.diff" 0.1.100)"

# Boundary of findings 1 and 2: two cfg copies, each with its own valid marker, are two gates and both pass.
mkdiff "$work/a7.diff" "$G" '#[cfg(unix)]' "// helper-gate: first in tools-v0.1.100 via $c1" "$CH" \
  '#[cfg(windows)]' "// helper-gate: first in tools-v0.1.100 via $c1" "$CH"
expect "two cfg copies, each with its own valid marker, are accepted" accepted "$(diffv "$work/a7.diff" 0.1.100)"

# Finding 3: a bogus marker on a keyword-free gate name, lowered from 0.1.102 to 0.1.100, is refused.
cat > "$work/a8.diff" <<EOF
diff --git a/$G b/$G
--- a/$G
+++ b/$G
@@ -1 +1,2 @@
-pub const BINARY_RELEASE: (u64, u64, u64) = (0, 1, 102);
+// helper-gate: first in tools-v0.1.100 via 0000000000
+$BR
EOF
expect "a bogus marker on a keyword-free gate name is rejected" rejected "$(diffv "$work/a8.diff" 0.1.101)"

# Finding 3 control: the same lowering with the commit that added the gate.
sed "s/0000000000/$c1/" "$work/a8.diff" > "$work/a9.diff"
expect "a valid marker on a keyword-free gate name is accepted (control)" accepted "$(diffv "$work/a9.diff" 0.1.101)"

# Finding 4: a marker naming the wrong release prefix is refused, and the output names the computed tag.
mkdiff "$work/a10.diff" "$G" "// helper-gate: first in rust-ci-v0.1.100 via $c1" "$CH"
expect "a marker naming rust-ci-v0.1.100 for gate 0.1.100 is rejected and names tools-v0.1.100" \
  "rejected naming tools-v0.1.100" "$(diffn "$work/a10.diff" 0.1.100 tools-v0.1.100)"

# Finding 4 control: the computed tag.
mkdiff "$work/a11.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $c1" "$CH"
expect "a marker naming the computed tag tools-v0.1.100 is accepted (control)" accepted "$(diffn "$work/a11.diff" 0.1.100 tools-v0.1.100)"

# Finding 4 control (option A): the in-progress version 0.1.112 has no tag yet, and its tag is cut with that release, so pre-targeting it stays accepted.
mkdiff "$work/a12.diff" "$G" "// helper-gate: first in tools-v0.1.112 via $c112" "$NX"
expect "a marker naming tools-v0.1.112 for the in-progress version, with no tag yet, is accepted (control)" accepted "$(diffv "$work/a12.diff" 0.1.112)"

# Finding 4: a released version below the current one must have its tag in the checkout. Neither tools-v0.1.110 nor rust-ci-v0.1.110 exists, so the computed tag is rust-ci-v0.1.110 and a marker naming it is refused for the missing tag.
LATE='pub const LATE_HELPER: (u64, u64, u64) = (0, 1, 110);'
mkdiff "$work/a13.diff" "$G" "// helper-gate: first in rust-ci-v0.1.110 via $c1" "$LATE"
expect "a marker naming the computed tag of a released version with no tag is rejected" "rejected naming rust-ci-v0.1.110" "$(diffn "$work/a13.diff" 0.1.112 rust-ci-v0.1.110)"

# Repository B: finding 5. A gate line moved by m_move, raised in place by c_raise, and a second cfg copy added by c_cfg2.
newrepo b
ci 99
put "$G" 'pub const A: () = ();' 'pub const B: () = ();'
put "$SRC/raise.rs" 'pub const RAISE_HELPER: (u64, u64, u64) = (0, 1, 99);'
commit r99 >/dev/null
g tag tools-v0.1.99
X='pub const X_HELPER: (u64, u64, u64) = (0, 1, 100);'
put "$G" 'pub const A: () = ();' 'pub const B: () = ();' "$X"
c_add=$(commit "add X_HELPER at 0.1.100")
put "$G" "$X" 'pub const A: () = ();' 'pub const B: () = ();'
m_move=$(commit "move X_HELPER to the top")
put "$SRC/raise.rs" 'pub const RAISE_HELPER: (u64, u64, u64) = (0, 1, 100);'
c_raise=$(commit "raise RAISE_HELPER to 0.1.100")
CFG='pub const CFG_HELPER: (u64, u64, u64) = (0, 1, 100);'
put "$SRC/cfg.rs" '#[cfg(unix)]' "$CFG"
commit "cfg unix copy" >/dev/null
put "$SRC/cfg.rs" '#[cfg(unix)]' "$CFG" '#[cfg(windows)]' "$CFG"
c_cfg2=$(commit "cfg windows copy")
ci 100
commit "release 0.1.100" >/dev/null
g tag tools-v0.1.100

# Precondition for finding 5: the cited commit really adds the gate line as a + line, so the move is a real move.
git -C "$R" show --format= "$m_move" -- "$G" > "$work/move.txt"
if ! grep -qxF "+$X" "$work/move.txt"; then
  echo "FAIL precondition: $m_move does not add the X_HELPER line"
  fails=$((fails + 1))
fi

# Finding 5: a citation of the commit that only moved the gate line is refused.
mkdiff "$work/b1.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $m_move" "$X"
expect "a marker citing a commit that only moved the gate line is rejected" rejected "$(diffv "$work/b1.diff" 0.1.100)"

# Finding 5 control: the commit that first added the gate.
mkdiff "$work/b2.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $c_add" "$X"
expect "a marker citing the commit that first added the gate is accepted (control)" accepted "$(diffv "$work/b2.diff" 0.1.100)"

# Finding 5 control: a commit that raised an existing gate from 0.1.99 to 0.1.100.
mkdiff "$work/b3.diff" "$SRC/raise.rs" "// helper-gate: first in tools-v0.1.100 via $c_raise" \
  'pub const RAISE_HELPER: (u64, u64, u64) = (0, 1, 100);'
expect "a marker citing the commit that raised an existing gate to 0.1.100 is accepted (control)" accepted "$(diffv "$work/b3.diff" 0.1.100)"

# Finding 5 control: a later commit that adds a second cfg copy of the same gate.
mkdiff "$work/b4.diff" "$SRC/cfg.rs" '#[cfg(windows)]' "// helper-gate: first in tools-v0.1.100 via $c_cfg2" "$CFG"
expect "a cfg-gated second copy added later is accepted when it cites that commit (control)" accepted "$(diffv "$work/b4.diff" 0.1.100)"

# Repository C: finding 5 root case. The gate is added by a root commit with no parent, on an unrelated 0.1.99 line.
newrepo c
ci 99
put "$SRC/rel.rs" 'pub const REL: () = ();'
commit r99 >/dev/null
g tag tools-v0.1.99
g checkout -q --orphan root100
find "$R" -mindepth 1 -maxdepth 1 ! -name .git -exec rm -rf {} +
ci 100
put "$G" 'pub const ROOT_HELPER: (u64, u64, u64) = (0, 1, 100);'
root=$(commit "root commit adding the gate")
g tag tools-v0.1.100
mkdiff "$work/c1.diff" "$G" "// helper-gate: first in tools-v0.1.100 via $root" 'pub const ROOT_HELPER: (u64, u64, u64) = (0, 1, 100);'
expect "a marker citing a root commit that adds the gate is accepted (control, no parent)" accepted "$(diffv "$work/c1.diff" 0.1.100)"

[ "$fails" = 0 ]
