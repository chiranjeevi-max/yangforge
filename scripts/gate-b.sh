#!/usr/bin/env bash
# Gate B: the production build through Playwright and axe on desktop and mobile.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -d node_modules ]; then
  npm ci
fi
npx playwright test
