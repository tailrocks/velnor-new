#!/usr/bin/env bash
set -euo pipefail

diff_file=""
tree_file=""
head_version=""
base_version=""
tag_version=""
base=""
while [ $# -gt 0 ]; do
  case "$1" in
    --diff) diff_file=$2; shift 2 ;;
    --tree) tree_file=$2; shift 2 ;;
    --current) head_version=$2; shift 2 ;;
    --base-version) base_version=$2; shift 2 ;;
    --tag-version) tag_version=$2; shift 2 ;;
    *) base=$1; shift ;;
  esac
done

manifest_version() {
  sed -n 's/^version = "\(.*\)"/\1/p' | head -n1
}

vmax() {
  printf '%s\n' "$@" | { grep -v '^$' || true; } | sort -V | tail -n1
}

gate_dirs="crates/velnor-gen crates/velnor-model crates/velnor-render crates/velnor-rust"
if [ -z "$head_version" ]; then
  [ -n "$base" ] || { echo "usage: $0 <base-ref> | --diff FILE --current 0.1.N [--base-version V] [--tag-version V] [--tree FILE]" >&2; exit 2; }
  head_version=$(git show "HEAD:crates/velnor-ci/Cargo.toml" | manifest_version)
  base_version=$(git show "$base:crates/velnor-ci/Cargo.toml" | manifest_version)
  tag_version=$(git tag -l 'tools-v*' | sed 's/^tools-v//' | sort -V | tail -n1)
fi
floor=$(vmax "$base_version" "$tag_version")
current=$(vmax "$floor" "$head_version")
scan_tree=0
if [ -n "$base_version" ] && [ "$(vmax "$base_version" "$head_version")" = "$head_version" ] && [ "$base_version" != "$head_version" ]; then
  scan_tree=1
fi
if [ -z "$diff_file" ]; then
  diff_file=$(mktemp)
  trap 'rm -f "$diff_file" "$tree_file"' EXIT
  git diff "$base...HEAD" -- $gate_dirs >"$diff_file"
  tree_file=$(mktemp)
  if [ "$scan_tree" = 1 ]; then
    git ls-files -- $(printf '%s/src ' $gate_dirs) | while IFS= read -r f; do
      printf 'diff --git a/%s b/%s\n@@ -0,0 +1 @@\n' "$f" "$f"
      sed 's/^/+/' "$f"
    done >"$tree_file"
  fi
fi

patch=${current##*.}
case "$patch" in '' | *[!0-9]*) echo "cannot read the velnor-ci version from '$current'" >&2; exit 2 ;; esac
series=${current%.*}
next="$series.$((patch + 1))"

is_released() {
  local v=$1
  [ "${v%.*}" = "$series" ] && [ "${v##*.}" -le "$patch" ]
}

release_ref() {
  local n=$1
  if git rev-parse -q --verify "refs/tags/tools-v0.1.$n^{commit}" >/dev/null; then
    echo "refs/tags/tools-v0.1.$n"
  elif [ "$n" != "$patch" ] || git rev-parse -q --verify "refs/tags/rust-ci-v0.1.$n^{commit}" >/dev/null; then
    echo "refs/tags/rust-ci-v0.1.$n"
  else
    echo "refs/tags/tools-v0.1.$n"
  fi
}

# count_gate <expression> <n>: how many lines on stdin are the gate expression at 0.1.<n>
count_gate() {
  GATE_EXPR="$1" awk -v n="$2" '
    function versioned(line, s) {
      s = line
      gsub(/[ \t]+/, "", s)
      return s ~ ("\\(0,1," n "\\)") || s ~ ("0\\.1\\." n "([^0-9]|$)")
    }
    function norm(line, s) {
      s = line
      gsub(/pub(\([a-z: ]+\))?[ \t]+/, "", s)
      gsub(/[ \t]+/, "", s)
      gsub(/\(0,1,[0-9]+\)|0\.1\.[0-9]+/, "V", s)
      return s
    }
    function strip(line, s) {
      s = line
      sub(/[ \t]*(\/\/|\/\*)[ \t]*helper-gate: first in (tools|rust-ci)-v0\.1\.[0-9]+ via [^ ]+([ \t]*\*\/)?/, "", s)
      sub(/helper-gate: first in (tools|rust-ci)-v0\.1\.[0-9]+ via [^ ]+/, "", s)
      return s
    }
    { line = strip($0); if (norm(line) == ENVIRON["GATE_EXPR"] && versioned(line)) c++ }
    END { print c + 0 }
  '
}

verify_correction() {
  local file=$1 gate=$2 n=$3 commit=$4 expression=$5 mtag=$6 ref prev_ref tag prev
  ref=$(release_ref "$n")
  prev_ref=$(release_ref "$((n - 1))")
  tag=${ref#refs/tags/}
  prev=${prev_ref#refs/tags/}
  if [ "$gate" != "0.1.$n" ]; then
    echo "$file: marker names $tag but the gate is $gate; the marker must name the gate's release" >&2
    return 1
  fi
  if [ "$mtag" != "$tag" ]; then
    echo "$file: marker names $mtag, but gate $gate's release tag is $tag" >&2
    return 1
  fi
  if ! git rev-parse -q --verify "$commit^{commit}" >/dev/null; then
    echo "$file: marker commit '$commit' is not a commit in this checkout" >&2
    return 1
  fi
  # The in-progress version has no tag yet: its tag is cut with this release, so its markers cite history in HEAD.
  local at=$ref at_name=$tag
  if [ "$n" = "$patch" ]; then
    at=HEAD
    at_name=HEAD
  elif ! git rev-parse -q --verify "$ref^{commit}" >/dev/null; then
    echo "$file: tag $tag is not in this checkout (fetch tags: git fetch --tags)" >&2
    return 1
  fi
  if ! git merge-base --is-ancestor "$commit" "$at"; then
    echo "$file: $commit is not in $at_name, so gate $gate is not shipped there" >&2
    return 1
  fi
  if ! git rev-parse -q --verify "$prev_ref^{commit}" >/dev/null; then
    echo "$file: tag $prev is not in this checkout, cannot confirm $commit is new (fetch tags)" >&2
    return 1
  fi
  local commit_sha prev_sha prev_version new old
  commit_sha=$(git rev-parse --verify "$commit^{commit}")
  prev_sha=$(git rev-parse --verify "$prev_ref^{commit}")
  if [ "$commit_sha" = "$prev_sha" ]; then
    echo "$file: $commit is the $prev release itself, so it cannot introduce gate $gate" >&2
    return 1
  fi
  if git merge-base --is-ancestor "$commit" "$prev_ref"; then
    prev_version=$(git show "$prev_ref:crates/velnor-ci/Cargo.toml" 2>/dev/null | manifest_version || true)
    if [ -z "$prev_version" ] || [ "$(vmax "$prev_version" "$gate")" != "$gate" ] || [ "$prev_version" = "$gate" ]; then
      echo "$file: $prev manifest is ${prev_version:-unreadable}, not below gate $gate" >&2
      return 1
    fi
  fi
  # The cited commit must add a copy of the gate: its file has more copies of the gate at 0.1.N than its first parent.
  # A root commit has no parent, so it counts as zero before.
  new=$({ git show "$commit:$file" 2>/dev/null || true; } | count_gate "$expression" "$n")
  old=0
  if git rev-parse -q --verify "$commit^" >/dev/null; then
    old=$({ git show "$commit^:$file" 2>/dev/null || true; } | count_gate "$expression" "$n")
  fi
  if [ "$new" -le "$old" ]; then
    echo "$file: $commit does not add gate $gate at 0.1.$n in this file ($new copies there, $old in its parent)" >&2
    return 1
  fi
  echo "helper gate correction: OK ($gate first in $tag via $commit)"
}

scan() {
  local tree=$1 file=$2
  awk -v series="$series" -v patch="$patch" -v tree="$tree" -v lo="${base_version##*.}" '
  function versions(line, out,    rest, n, v) {
    n = 0
    rest = line
    while (match(rest, /\(0, ?1, ?[0-9]+\)|0\.1\.[0-9]+/)) {
      v = substr(rest, RSTART, RLENGTH)
      gsub(/[() ]/, "", v)
      gsub(/,/, ".", v)
      out[++n] = v
      rest = substr(rest, RSTART + RLENGTH)
    }
    return n
  }
  function marker(line, out,    m, t) {
    if (!match(line, /helper-gate: first in (tools|rust-ci)-v0\.1\.[0-9]+ via [^ ]+/)) return 0
    m = substr(line, RSTART, RLENGTH)
    t = m
    sub(/^helper-gate: first in /, "", t)
    out["tag"] = substr(t, 1, index(t, " via ") - 1)
    match(m, /0\.1\.[0-9]+/)
    out["n"] = substr(m, RSTART + 4, RLENGTH - 4)
    out["commit"] = substr(m, index(m, " via ") + 5)
    return 1
  }
  function countm(line,    s, c) {
    s = line
    c = 0
    while (match(s, /helper-gate: first in /)) {
      c++
      s = substr(s, RSTART + RLENGTH)
    }
    return c
  }
  function norm(line,    s) {
    s = line
    gsub(/pub(\([a-z: ]+\))?[ \t]+/, "", s)
    gsub(/[ \t]+/, "", s)
    gsub(/\(0,1,[0-9]+\)|0\.1\.[0-9]+/, "V", s)
    return s
  }
  function kind(line) {
    return (line ~ /^[ \t]*(\/\/|\/\*|\*)/) ? "c" : "k"
  }
  function strip(line,    s) {
    s = line
    sub(/[ \t]*(\/\/|\/\*)[ \t]*helper-gate: first in (tools|rust-ci)-v0\.1\.[0-9]+ via [^ ]+([ \t]*\*\/)?/, "", s)
    sub(/helper-gate: first in (tools|rust-ci)-v0\.1\.[0-9]+ via [^ ]+/, "", s)
    return s
  }
  /^diff --git / { file = $4; sub(/^b\//, "", file); counted = (file ~ /^crates\/velnor-(gen|model|render|rust)\/src\//); prevnew = ""; prevadded = 0; blk++; last = ""; bm = 0; next }
  /^@@/ { prevnew = ""; prevadded = 0; blk++; last = ""; bm = 0; next }
  /^\+\+\+ |^--- / { next }
  /^-/ {
    if (last == "+") blk++
    last = "-"
    bm = 0
    if (counted) {
      rtext = substr($0, 2)
      nr = versions(rtext, rv)
      if (nr > 0 && (tolower(rtext) ~ /helper|gate|minimum|at_least|pin|_since/ || rtext ~ /(^|[[:space:]])MIN_[A-Z0-9_]+/)) {
        ri = ++rmN[blk]
        fk = file SUBSEP rtext
        frN[fk] = frN[fk] + 1
        fr[fk SUBSEP frN[fk]] = blk SUBSEP ri
        rmNorm[blk SUBSEP ri] = norm(rtext)
        rmKind[blk SUBSEP ri] = kind(rtext)
        for (j = 1; j <= nr; j++) rmVer[blk SUBSEP ri SUBSEP rv[j]] = 1
      }
    }
    next
  }
  /^[ +]/ {
    text = substr($0, 2)
    if ($0 ~ /^ /) { blk++; last = " " } else last = "+"
    above = prevnew
    aboveadded = prevadded
    prevnew = text
    prevadded = ($0 ~ /^\+/)
    if (!prevadded) {
      # an unchanged gate directly under a block of added marker comments; bm counts those markers
      if (counted && bm > 0 && aboveadded && versions(strip(above), av) == 0) {
        if (bm > 1) { printf "MULTI\t%s\t%s\n", file, text; bm = 0; next }
        added[++count] = file SUBSEP strip(text)
        blkOf[count] = blk
        markN[count] = bmn
        markC[count] = bmc
        markT[count] = bmt
        ctx[count] = 1
      }
      bm = 0
      next
    }
    if (!tree && tolower(text) ~ /^[ \t]*(\/\/|\/\*|\*).*(first released in|not tagged yet)/) { printf "PROSE\t%s\t%s\n", file, text; bm = 0; next }
    if (!tree && text ~ /^[ \t]*(\/\/|\/\*|\*).*helper-gate:|[;,{}][ \t]*\/\/.*helper-gate:/ && !marker(text, probe_mk)) { printf "MARKER\t%s\t%s\n", file, text; bm = 0; next }
    if (!counted) { bm = 0; next }
    nm = countm(text)
    iscom = (kind(text) == "c")
    if (nm > 1) { printf "MULTI\t%s\t%s\n", file, strip(text); bm = 0; next }
    if (iscom && nm == 1) {
      # an own-line marker joins the block above the next gate line
      marker(text, own)
      bm++
      bmn = own["n"]; bmc = own["commit"]; bmt = own["tag"]
      delete own
      next
    }
    stripped = strip(text)
    total = iscom ? 0 : bm + nm
    if (total > 1) { printf "MULTI\t%s\t%s\n", file, stripped; bm = 0; next }
    if (total == 1) {
      # every marked gate is verified, whatever its name: the keyword filter only selects unmarked lines
      if (nm == 1) { marker(text, mk); gn = mk["n"]; gc = mk["commit"]; gt = mk["tag"]; delete mk }
      else { gn = bmn; gc = bmc; gt = bmt }
      bm = 0
      if (versions(stripped, probe) == 0) next
      added[++count] = file SUBSEP stripped
      blkOf[count] = blk
      kindOf[count] = kind(stripped)
      markN[count] = gn
      markC[count] = gc
      markT[count] = gt
      next
    }
    if (tolower(stripped) ~ /helper|gate|minimum|at_least|pin|_since/ || stripped ~ /(^|[[:space:]])MIN_[A-Z0-9_]+/) {
      added[++count] = file SUBSEP stripped
      blkOf[count] = blk
      kindOf[count] = kind(stripped)
      markN[count] = ""
      markC[count] = ""
      markT[count] = ""
    }
    if (!iscom) bm = 0
  }
  END {
    for (i = 1; i <= count; i++) {
      if (ctx[i] || markN[i] != "") continue
      fk = added[i]
      for (j = 1; j <= frN[fk]; j++) {
        if (fr[fk SUBSEP j] in taken) continue
        taken[fr[fk SUBSEP j]] = 1
        same[i] = 1
        break
      }
    }
    for (i = 1; i <= count; i++) {
      if (ctx[i] || (i in same)) continue
      split(added[i], parts, SUBSEP)
      b = blkOf[i]
      for (j = 1; j <= rmN[b]; j++) {
        if ((b SUBSEP j) in taken || rmKind[b SUBSEP j] != kindOf[i] || rmNorm[b SUBSEP j] != norm(parts[2])) continue
        pair[i] = j
        taken[b SUBSEP j] = 1
        break
      }
    }
    for (i = 1; i <= count; i++) {
      if (ctx[i] || (i in same) || (i in pair)) continue
      b = blkOf[i]
      for (j = 1; j <= rmN[b]; j++) {
        if ((b SUBSEP j) in taken || rmKind[b SUBSEP j] != kindOf[i]) continue
        pair[i] = j
        taken[b SUBSEP j] = 1
        break
      }
    }
    for (i = 1; i <= count; i++) {
      split(added[i], parts, SUBSEP)
      n = versions(parts[2], found)
      for (k = 1; k <= n; k++) {
        if (i in same) continue
        if (!ctx[i] && markN[i] == "" && (i in pair) && ((blkOf[i] SUBSEP pair[i] SUBSEP found[k]) in rmVer)) continue
        # a marked copy is keyed by its own marker, so each marker line is verified; an unmarked copy is a repeat of any copy already seen
        if (markN[i] != "") {
          mkey = added[i] SUBSEP markC[i] SUBSEP markN[i] SUBSEP found[k]
          if (mkey in seenm) continue
          seenm[mkey] = 1
        } else if ((added[i] SUBSEP found[k]) in seen) {
          continue
        }
        seen[added[i] SUBSEP found[k]] = 1
        if (tree) {
          split(found[k], tv, ".")
          if (tv[1] "." tv[2] != series || tv[3] + 0 <= lo + 0 || tv[3] + 0 > patch) continue
        }
        if (markN[i] != "") {
          printf "VERIFY\t%s\t%s\t%s\t%s\t%s\t%s\n", parts[1], found[k], markN[i], markC[i], norm(parts[2]), markT[i]
          continue
        }
        split(found[k], v, ".")
        if (v[1] "." v[2] != series || v[3] + 0 > patch) continue
        printf "BAD\t%s\t%s\t%s\n", parts[1], found[k], parts[2]
      }
    }
  }
  ' "$file"
}

report=$(scan 0 "$diff_file")
if [ -n "$tree_file" ] && [ "$scan_tree" = 1 ]; then
  report=$(printf '%s\n%s' "$report" "$(scan 1 "$tree_file")")
fi

bad=0
while IFS=$'\t' read -r kind f1 f2 f3 f4 f5 f6; do
  case "$kind" in
    VERIFY)
      if is_released "$f2"; then
        verify_correction "$f1" "$f2" "$f3" "$f4" "$f5" "$f6" || bad=1
      else
        printf '%s: gate %s is unreleased (tools-v%s is the latest tag) and must carry no marker\n' "$f1" "$f2" "$current" >&2
        bad=1
      fi ;;
    PROSE)
      printf '%s: prose gate marker %s\n  use `// helper-gate: first in tools-v0.1.N via <commit>` on a released gate; leave unreleased gates unmarked\n' "$f1" "$f2" >&2
      bad=1 ;;
    MARKER)
      printf '%s: helper-gate marker is not the released form: %s\n  use `// helper-gate: first in tools-v0.1.N via <commit>` on a released gate; leave unreleased gates unmarked\n' "$f1" "$f2" >&2
      bad=1 ;;
    MULTI)
      printf '%s: gate line carries more than one helper-gate marker: %s\n  a gate carries one marker, on the line above it or inline\n' "$f1" "$f2" >&2
      bad=1 ;;
    BAD)
      printf '%s: gate %s, but tools-v%s is already released; use %s\n  %s\n' "$f1" "$f2" "$f2" "$next" "$f3" >&2
      bad=1 ;;
  esac
done <<<"$report"

if [ "$bad" != 0 ]; then
  echo "helper gates must be above velnor-ci $current (this tree), or at or below it with the released marker" >&2
  exit 1
fi
echo "helper gates: OK (every added gate is above velnor-ci $current or carries a verified correction marker)"
