#!/usr/bin/env bash
# Static scan for TypeScript escape hatches in the shipped web sources. Scans
# web/src/**/*.{ts,tsx} and fails on `: any`, `as any`, `<any>`, `Array<any>`,
# `@ts-ignore`, and `@ts-expect-error`; declarations and test files are excluded.
set -euo pipefail
cd "$(dirname "$0")/.."

status=0
if [ -d web/src ]; then
  while IFS= read -r file; do
    case "$file" in
      *.d.ts|*.test.ts|*.test.tsx|*.spec.ts|*.spec.tsx) continue ;;
    esac
    matches="$(grep -nE '(:[[:space:]]*any\b|as[[:space:]]+any\b|<[[:space:]]*any[[:space:]]*>|Array<[[:space:]]*any[[:space:]]*>|@ts-ignore|@ts-expect-error)' "$file" || true)"
    if [ -n "$matches" ]; then
      while IFS= read -r hit; do
        printf '%s:%s\n' "$file" "$hit"
      done <<< "$matches"
      status=1
    fi
  done < <(find web/src -type f \( -name '*.ts' -o -name '*.tsx' \) | sort)
fi

if [ "$status" -ne 0 ]; then
  echo "no-any scan: forbidden TypeScript escape hatches found" >&2
else
  echo "no-any scan: clean"
fi
exit "$status"
