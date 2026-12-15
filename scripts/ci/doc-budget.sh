#!/usr/bin/env bash
# Documentation budget and link-integrity guard (docs/DOC_POLICY.md § Budgets).
# Needs only bash, coreutils, grep, awk and git, so the docs-only CI lane can run it.
#
# Checks over tracked Markdown under docs/ (docs/learning and docs/assets are outside
# the schema):
#   1. size       an index (docs/*.md) and a topic file (docs/<dir>/*.md) stay under their cap
#   2. legacy     LEGACY files are exempt from the size check only; a listed file that is
#                 already under its cap (or gone) fails, so the list can only shrink (it is empty)
#   3. links      every relative Markdown link resolves to an existing file
#   4. reachable  every topic file is linked from exactly one docs/*.md index
#   5. wrap       topic prose lines stay within 100 columns (docs/limitations, tables, fences, link-only
#                 lines, lines with a URL and lines that are one unbreakable token are skipped)
#   6. register   once docs/limitations/ exists: "### `id`" ids are unique and the
#                 "Entries:" count on docs/LIMITATIONS.md equals the number of headings
#
# Usage:  scripts/ci/doc-budget.sh [--self-test]
# Env:    DOC_BUDGET_STRICT="path ..."  treat these files or directories as off the
#         LEGACY list, so a split can be tested before the list is edited.

set -u
# Byte semantics everywhere: no UTF-8 locale name is assumed (it differs per OS). Wrap widths
# are counted in characters by dropping UTF-8 continuation bytes (see char_len).
LC_ALL=C
export LC_ALL

# ---------------------------------------------------------------- cap table (bytes)
CAP_INDEX=8192          # any other docs/*.md index
CAP_TOPIC=16384         # docs/<dir>/*.md
CAP_LIMITATIONS=32768   # docs/limitations/*.md
WRAP_COLS=100
# Per-file overrides (path:cap).
CAP_OVERRIDES=(
  "docs/ARCHITECTURE.md:12288"
  "docs/REVIEW_FOCUS.md:35457"
)

# ---------------------------------------------------------------- LEGACY allowlist
# Files exempt from the size check only. Empty: every doc is inside its budget, and a new
# name here needs a matching change to docs/DOC_POLICY.md. The guard fails on a listed file
# that is under its cap, so a name cannot outlive its split.
LEGACY=()
# Test hook: a set DOC_BUDGET_LEGACY (even empty) replaces the list above.
if [ -n "${DOC_BUDGET_LEGACY+x}" ]; then
  # shellcheck disable=SC2206
  LEGACY=($DOC_BUDGET_LEGACY)
fi

# ---------------------------------------------------------------- checks
FAILS=0
fail() { echo "doc-budget: FAIL: $1: $2" >&2; FAILS=$((FAILS + 1)); }

in_legacy() {
  local f
  for f in "${LEGACY[@]+"${LEGACY[@]}"}"; do [ "$f" = "$1" ] && return 0; done
  return 1
}

is_strict() {
  local s
  for s in ${DOC_BUDGET_STRICT:-}; do
    s="${s%/}"
    { [ "$1" = "$s" ] || [[ "$1" == "$s"/* ]]; } && return 0
  done
  return 1
}

cap_for() {
  local o
  for o in "${CAP_OVERRIDES[@]}"; do
    [ "${o%%:*}" = "$1" ] && { echo "${o#*:}"; return; }
  done
  case "$1" in
    docs/limitations/*) echo "$CAP_LIMITATIONS" ;;
    docs/*/*) echo "$CAP_TOPIC" ;;
    *) echo "$CAP_INDEX" ;;
  esac
}

# Characters in $1: bytes minus UTF-8 continuation bytes (0x80-0xBF); the same on every OS.
char_len() { printf '%s' "$1" | LC_ALL=C tr -d '\200-\277' | wc -c | tr -d ' '; }

run_checks() {
  cd "$(git rev-parse --show-toplevel)" || exit 2
  local files=() topics=() f
  while IFS= read -r f; do
    case "$f" in
      docs/learning/* | docs/assets/*) continue ;;
      docs/*/*.md) files+=("$f"); topics+=("$f") ;;
      docs/*.md) files+=("$f") ;;
    esac
  done < <(git ls-files -- docs)

  # 1 + 2: size and the LEGACY allowlist
  local size cap
  for f in "${files[@]+"${files[@]}"}"; do
    size=$(wc -c < "$f" | tr -d " ")
    cap=$(cap_for "$f")
    if in_legacy "$f" && ! is_strict "$f"; then
      [ "$size" -le "$cap" ] && fail "$f" "is $size B, under its $cap B cap: remove it from LEGACY"
    elif [ "$size" -gt "$cap" ]; then
      fail "$f" "is $size B, over its $cap B cap"
    fi
  done
  for f in "${LEGACY[@]+"${LEGACY[@]}"}"; do
    [ -f "$f" ] || fail "$f" "is on LEGACY but does not exist: remove it"
  done

  # 3 + 4: links (one awk pass emits "source<TAB>normalized-target")
  local links src tgt
  links=$(awk '
    function norm(dir, t,   n, i, parts, out, m, p) {
      if (t ~ /^\//) p = substr(t, 2); else p = (dir == "" ? t : dir "/" t)
      n = split(p, parts, "/"); m = 0
      for (i = 1; i <= n; i++) {
        if (parts[i] == "" || parts[i] == ".") continue
        if (parts[i] == "..") { if (m > 0) m--; continue }
        out[++m] = parts[i]
      }
      p = ""
      for (i = 1; i <= m; i++) p = p (i > 1 ? "/" : "") out[i]
      return p
    }
    FNR == 1 { fence = 0; dir = FILENAME; sub(/\/?[^\/]*$/, "", dir) }
    /^[ \t]*(```|~~~)/ { fence = !fence; next }
    fence { next }
    {
      line = $0
      gsub(/`[^`]*`/, "", line)
      while (match(line, /\]\([^)]*\)/)) {
        t = substr(line, RSTART + 2, RLENGTH - 3)
        line = substr(line, RSTART + RLENGTH)
        sub(/^</, "", t); sub(/[ \t].*$/, "", t); sub(/>$/, "", t); sub(/#.*$/, "", t)
        if (t == "" || t ~ /^[a-zA-Z][a-zA-Z0-9+.-]*:/) continue
        print FILENAME "\t" norm(dir, t)
      }
    }' "${files[@]+"${files[@]}"}")
  # No associative array (bash 3.2 on macOS has none): "target<TAB>index" lines, grepped later.
  local inbound=""
  while IFS=$'\t' read -r src tgt; do
    [ -n "$src" ] || continue
    if [ ! -e "$tgt" ]; then
      fail "$src" "broken link to $tgt"
    else
      case "$src" in docs/*/*) ;; *) inbound="$inbound$tgt"$'\t'"$src"$'\n' ;; esac
    fi
  done <<< "$links"
  local linkers n
  for f in "${topics[@]+"${topics[@]}"}"; do
    # distinct indexes linking to this topic file
    linkers=$(printf '%s' "$inbound" | awk -F'\t' -v t="$f" '$1 == t { print $2 }' | sort -u | grep -c . || true)
    n=$linkers
    [ "$n" -eq 1 ] || fail "$f" "linked from $n indexes (want exactly 1)"
  done

  # 5: wrap, topic files only (stdin is /dev/null: with no topic files awk would read it)
  # Limitations entries are moved byte for byte, so the register is not re-wrapped.
  local out wrapped=()
  for f in "${topics[@]+"${topics[@]}"}"; do
    case "$f" in docs/limitations/*) ;; *) wrapped+=("$f") ;; esac
  done
  # awk is only a prefilter: length() counts bytes on BSD awk, and bytes are never fewer than
  # characters, so every real offender is a candidate. Each candidate is then re-counted in characters.
  out=$(awk -v max="$WRAP_COLS" '
    FNR == 1 { fence = 0 }
    /^[ \t]*(```|~~~)/ { fence = !fence; next }
    fence || /^[ \t]*\|/ || /https?:\/\// { next }
    /^[ \t]*([-*+][ \t]+)?\[[^]]*\]\([^)]*\)[ \t]*$/ { next }
    /^[ \t]*[^ \t]+[ \t]*$/ { next }
    length($0) > max { printf "%s\t%d\t%s\n", FILENAME, FNR, $0 }
  ' "${wrapped[@]+"${wrapped[@]}"}" < /dev/null)
  if [ -n "$out" ]; then
    local lno text cols
    while IFS=$'\t' read -r f lno text; do
      cols=$(char_len "$text")
      [ "$cols" -gt "$WRAP_COLS" ] && fail "$f" "$lno: line is $cols columns (max $WRAP_COLS)"
    done <<< "$out"
  fi

  # 6: limitations register (inert until docs/limitations/ has files)
  local lim=() count="" ids dup entries
  for f in "${topics[@]+"${topics[@]}"}"; do
    case "$f" in docs/limitations/*) lim+=("$f") ;; esac
  done
  if [ "${#lim[@]}" -gt 0 ]; then
    ids=$(grep -H -o '^### `[^`]*`' "${lim[@]}" || true)
    count=$(printf '%s' "$ids" | grep -c . || true)
    dup=$(printf '%s\n' "$ids" | grep . | sed 's/^\([^:]*\):### /\1 /' | awk '
      { id = $2; files[id] = files[id] (files[id] == "" ? "" : ", ") $1; seen[id]++ }
      END { for (id in seen) if (seen[id] > 1) print id "\t" files[id] }')
    while IFS=$'\t' read -r id where; do
      [ -n "$id" ] && fail "${where%%,*}" "duplicate limitation id $id (in $where)"
    done <<< "$dup"
    entries=$(grep -m1 -o 'Entries:[^0-9]*[0-9]*' docs/LIMITATIONS.md 2>/dev/null | grep -o '[0-9]*$' || true)
    if [ -z "$entries" ]; then
      fail docs/LIMITATIONS.md "no \"Entries: N\" line"
    elif [ "$entries" -ne "$count" ]; then
      fail docs/LIMITATIONS.md "Entries: says $entries but docs/limitations/ has $count headings"
    fi
  fi

  if [ "$FAILS" -eq 0 ]; then
    echo "doc-budget: ok (${#files[@]} files${count:+, $count limitation entries})"
    return 0
  fi
  echo "doc-budget: $FAILS failure(s)" >&2
  return 1
}

# ---------------------------------------------------------------- self-test
self_test() {
  local self tmp fx rc outf bad=0
  self="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
  tmp=$(mktemp -d) || exit 2
  trap "rm -rf \"$tmp\"" EXIT
  outf="$tmp/out"

  words() { yes 'lorem ipsum' | head -c "$1"; }
  # fixture NAME: fresh git repo with one clean index linking one clean topic
  fixture() {
    fx="$tmp/$1"; mkdir -p "$fx/docs/core"
    git -C "$fx" init -q
    printf '# A\n\n[t](core/t.md)\n' > "$fx/docs/A.md"
    printf '# T\n\nshort prose\n' > "$fx/docs/core/t.md"
  }
  # expect NAME WANT(0|1) [PATTERN]: run the guard in the fixture and check rc + output
  expect() {
    git -C "$fx" add -A
    (cd "$fx" && env -u DOC_BUDGET_STRICT DOC_BUDGET_LEGACY="${LEG-}" "${ENVX[@]}" bash "$self" > "$outf" 2>&1)
    rc=$?
    if [ "$rc" -ne "$2" ] || { [ -n "${3-}" ] && ! grep -q -- "$3" "$outf"; }; then
      echo "self-test FAIL: $1 (rc=$rc, want $2, pattern '${3-}')" >&2; sed 's/^/  | /' "$outf" >&2
      bad=1
    else
      echo "self-test ok: $1"
    fi
  }
  ENVX=(env); LEG=""

  fixture clean;                                                  expect "clean tree passes" 0 "ok"
  fixture broken; printf '[x](missing.md)\n' >> "$fx/docs/core/t.md"
                                                                  expect "broken link fails" 1 "core/t.md: broken link"
  fixture linkok; printf '[x](http://a.b/c) [m](mailto:a@b) [a](#h) `[c](nope.md)`\n' >> "$fx/docs/core/t.md"
                                                                  expect "external, anchor, code links ignored" 0
  fixture bigtopic; words 17000 > "$fx/docs/core/t.md";           expect "oversized topic fails" 1 "core/t.md: is 17000 B"
  fixture bigindex; words 9000 > "$fx/docs/A.md"; printf '[t](core/t.md)\n' >> "$fx/docs/A.md"
                                                                  expect "oversized index fails" 1 "docs/A.md: is"
                                                                  LEG="docs/A.md" expect "LEGACY exempts oversized index" 0
  fixture stale;                                                  LEG="docs/A.md" expect "LEGACY file under cap fails" 1 "docs/A.md.*remove it from LEGACY"
  fixture ghost;                                                  LEG="docs/Z.md" expect "LEGACY missing file fails" 1 "docs/Z.md.*does not exist"
  fixture strict; words 9000 > "$fx/docs/A.md"; printf '[t](core/t.md)\n' >> "$fx/docs/A.md"
  ENVX=(env DOC_BUDGET_STRICT=docs/A.md)
  LEG="docs/A.md" expect "STRICT file ignores LEGACY" 1 "docs/A.md: is"
  ENVX=(env DOC_BUDGET_STRICT=docs); LEG="docs/A.md" expect "STRICT directory ignores LEGACY" 1 "docs/A.md: is"
  ENVX=(env); LEG=""
  fixture orphan; printf '# U\n' > "$fx/docs/core/u.md";           expect "unlinked topic fails" 1 "core/u.md: linked from 0"
  fixture twice; printf '# B\n\n[t](core/t.md)\n' > "$fx/docs/B.md"
                                                                  expect "topic linked from two indexes fails" 1 "core/t.md: linked from 2"
  fixture twicelinks; printf '[t](core/t.md) [t](core/t.md#x)\n' >> "$fx/docs/A.md"
                                                                  expect "two links from one index pass" 0
  fixture wrap; { printf 'word %.0s' $(seq 1 21); echo; } >> "$fx/docs/core/t.md"
                                                                  expect "long topic line fails" 1 "core/t.md.*105 columns"
  # 99 characters but 101 bytes (two 2-byte "é"): passes; 101 characters: fails
  fixture wrapmb; { printf 'a '; printf 'é%.0s' 1 2; printf 'x%.0s' $(seq 1 95); echo; } >> "$fx/docs/core/t.md"
                                                                  expect "99 characters over 100 bytes pass wrap" 0
  fixture wrapmb101; { printf 'a '; printf 'é%.0s' 1 2; printf 'x%.0s' $(seq 1 97); echo; } >> "$fx/docs/core/t.md"
                                                                  expect "101 characters fail wrap" 1 "core/t.md.*101 columns"
  fixture wraptoken; { printf 'x%.0s' $(seq 1 150); echo; } >> "$fx/docs/core/t.md"
                                                                  expect "a line that is one unbreakable token skips wrap" 0
  fixture wrapok
  { printf '| %s |\n' "$(printf 'x%.0s' $(seq 1 120))"
    printf 'see https://example.com/%s\n' "$(printf 'x%.0s' $(seq 1 120))"
    printf -- '- [%s](../A.md)\n' "$(printf 'x%.0s' $(seq 1 120))"
    printf '```\n%s\n```\n' "$(printf 'x%.0s' $(seq 1 120))"; } >> "$fx/docs/core/t.md"
                                                                  expect "tables, URLs, link-only lines, fences skip wrap" 0
  fixture idxwrap; { printf 'x%.0s' $(seq 1 150); echo; } >> "$fx/docs/A.md"
                                                                  expect "wrap is not checked on indexes" 0

  # per-file cap overrides (CAP_OVERRIDES)
  fixture archmid; words 10000 > "$fx/docs/ARCHITECTURE.md"
                                                                  expect "ARCHITECTURE.md between 8192 and 12288 B passes" 0
  fixture plainmid; words 10000 > "$fx/docs/A.md"; printf '[t](core/t.md)\n' >> "$fx/docs/A.md"
                                                                  expect "ordinary index of that size fails" 1 "docs/A.md: is"
  fixture archbig; words 12289 > "$fx/docs/ARCHITECTURE.md"
                                                                  expect "ARCHITECTURE.md over 12288 B fails" 1 "docs/ARCHITECTURE.md: is 12289 B, over its 12288"
  fixture revok; words 35457 > "$fx/docs/REVIEW_FOCUS.md";        expect "REVIEW_FOCUS.md at 35457 B passes" 0
  fixture revbig; words 35458 > "$fx/docs/REVIEW_FOCUS.md";       expect "REVIEW_FOCUS.md at 35458 B fails" 1 "docs/REVIEW_FOCUS.md: is 35458 B, over its 35457"

  # limitations register
  limfx() {
    fixture "$1"; mkdir -p "$fx/docs/limitations"
    printf '# L\n\nEntries: %s\n\n[a](limitations/a.md) [b](limitations/b.md)\n' "$2" > "$fx/docs/LIMITATIONS.md"
    printf '### `one`\n\ntext\n\n### `two`\n' > "$fx/docs/limitations/a.md"
    printf '### `three`\n' > "$fx/docs/limitations/b.md"
  }
  limfx limok 3;                                                  expect "limitations register passes and prints count" 0 "3 limitation entries"
  limfx limdup 3; printf '### `one`\n' >> "$fx/docs/limitations/b.md"
                                                                  expect "duplicate limitation id fails" 1 "limitations/.*duplicate limitation id .one"
  limfx limcnt 4;                                                 expect "Entries mismatch fails" 1 "LIMITATIONS.md: Entries: says 4 but.*has 3"
  limfx limnone 3; printf '# L\n\n[a](limitations/a.md) [b](limitations/b.md)\n' > "$fx/docs/LIMITATIONS.md"
                                                                  expect "missing Entries line fails" 1 "no \"Entries"
  limfx limbig 3; words 33000 > "$fx/docs/limitations/c.md"; printf '[c](limitations/c.md)\n' >> "$fx/docs/LIMITATIONS.md"
                                                                  expect "limitations file over 32 KB fails" 1 "limitations/c.md: is 33000"
  limfx limmid 3; words 20000 > "$fx/docs/limitations/c.md"; printf '[c](limitations/c.md)\n' >> "$fx/docs/LIMITATIONS.md"
                                                                  expect "limitations file under 32 KB passes (topic cap lifted)" 0
  limfx limwrap 3; { printf 'x%.0s' $(seq 1 150); echo; } >> "$fx/docs/limitations/a.md"
                                                                  expect "wrap is not checked on the limitations register" 0

  # out of schema
  fixture outside; mkdir -p "$fx/docs/learning" "$fx/docs/assets"
  words 50000 > "$fx/docs/learning/big.md"; printf '[x](gone.md)\n' > "$fx/docs/assets/a.md"
                                                                  expect "docs/learning and docs/assets are ignored" 0

  [ "$bad" -eq 0 ] && echo "doc-budget self-test: all passed"
  return "$bad"
}

case "${1-}" in
  --self-test) self_test; exit $? ;;
  "") run_checks; exit $? ;;
  *) echo "usage: $0 [--self-test]" >&2; exit 2 ;;
esac
