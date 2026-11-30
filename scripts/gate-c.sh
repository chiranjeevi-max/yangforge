#!/usr/bin/env bash
set -euo pipefail
test -z "$(git status --porcelain)"
test "$(git rev-list --merges HEAD | wc -l)" -eq 0
for sha in $(git rev-list HEAD); do
  git verify-commit "$sha" >/dev/null
  git show -s --format=%B "$sha" | grep -q "^Signed-off-by: "
done
attribution='Co-Authored[-]By|generated[ ]by|claude|openai|chatgpt|gemini|ai-assisted'
if git log --format=%B | grep -iE "$attribution"; then
  echo "gate-c: attribution found" >&2
  exit 1
fi
slop='Lorem[ ]ipsum|Co-Authored[-]By|Generated[ ]by[ ]AI|Elevate[ ]your|Seamless[ ]experience|Unleash[ ]the[ ]power'
if git grep -iE "$slop" -- ':!*.lock' ':!package-lock.json' ':!pnpm-lock.yaml'; then
  echo "gate-c: slop vocabulary found" >&2
  exit 1
fi
echo "GATE C: PASS"
