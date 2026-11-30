#!/usr/bin/env bash
# Static scan for panic paths in production Rust.
#
# It scans crates/*/src only, skips /tests/ paths, and drops everything from a
# line starting with #[cfg(test)] to EOF. Every test module in this repository
# must therefore be the last item in its file.
set -euo pipefail
cd "$(dirname "$0")/.."

status=0
while IFS= read -r file; do
  [ -n "$file" ] || continue
  matches="$(awk '/^#\[cfg\(test\)\]/{exit} {print}' "$file" \
    | grep -nE '\.unwrap\(|\.expect\(|panic!\(|todo!\(|unimplemented!\(|unreachable!\(' \
    || true)"
  if [ -n "$matches" ]; then
    while IFS= read -r hit; do
      printf '%s:%s\n' "$file" "$hit"
    done <<< "$matches"
    status=1
  fi
done < <(find crates -type f -name '*.rs' 2>/dev/null \
  | sort \
  | grep -E '^crates/[^/]+/src/' \
  | grep -v '/tests/' \
  || true)

if [ "$status" -ne 0 ]; then
  echo "panic scan: forbidden constructs found" >&2
else
  echo "panic scan: clean"
fi
exit "$status"
