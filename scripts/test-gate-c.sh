#!/usr/bin/env bash
# Self-test for gate-c.sh. The gate must fail on an attribution token in a
# commit message and on a slop phrase in a tracked file, and pass on a clean
# clone. The offending strings are assembled at run time so this script does
# not trip its own scan.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
tmp_root="$(mktemp -d "${TMPDIR:-/tmp}/yangforge-gate-c.XXXXXX")"
cleanup() {
  rm -rf "$tmp_root"
}
trap cleanup EXIT

fail() {
  echo "gate-c self-test: $*" >&2
  exit 1
}

run_gate() {
  local repo="$1"
  local log="$2"
  if (cd "$repo" && bash scripts/gate-c.sh) >"$log" 2>&1; then
    return 0
  fi
  return 1
}

clone_repo() {
  local name="$1"
  local target="$tmp_root/$name"
  GIT_TERMINAL_PROMPT=0 git clone --quiet --no-hardlinks "$root" "$target" >/dev/null
  printf '%s\n' "$target"
}

# 1. Clean clone: the gate passes.
clean="$(clone_repo clean)"
if ! run_gate "$clean" "$tmp_root/clean.log"; then
  cat "$tmp_root/clean.log" >&2
  fail "clean clone did not pass"
fi
grep -q "GATE C: PASS" "$tmp_root/clean.log" || fail "clean clone printed no PASS"

# 2. Attribution token in a commit message: the gate exits non-zero.
attribution="$(clone_repo attribution)"
token="Co-Authored""-By: gate-c self-test"
GIT_TERMINAL_PROMPT=0 git -C "$attribution" commit -S -s --allow-empty \
  -m "test: attribution probe" -m "$token" >/dev/null
if run_gate "$attribution" "$tmp_root/attribution.log"; then
  cat "$tmp_root/attribution.log" >&2
  fail "attribution commit was accepted"
fi
grep -q "gate-c: attribution found" "$tmp_root/attribution.log" \
  || fail "attribution failure was not reported by the gate"

# 3. Slop phrase in a tracked file: the gate exits non-zero.
slop_repo="$(clone_repo slop)"
phrase="Lorem"" ipsum"
printf '%s\n' "$phrase" >"$slop_repo/slop.txt"
GIT_TERMINAL_PROMPT=0 git -C "$slop_repo" add slop.txt
GIT_TERMINAL_PROMPT=0 git -C "$slop_repo" commit -S -s \
  -m "test: slop probe" >/dev/null
if run_gate "$slop_repo" "$tmp_root/slop.log"; then
  cat "$tmp_root/slop.log" >&2
  fail "tracked slop phrase was accepted"
fi
grep -q "gate-c: slop vocabulary found" "$tmp_root/slop.log" \
  || fail "slop failure was not reported by the gate"

echo "gate-c self-test: PASS"
