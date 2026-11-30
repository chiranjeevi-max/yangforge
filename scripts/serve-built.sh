#!/usr/bin/env bash
# Build the workbench, then serve the production static assets on loopback with
# a manual clock. A source checkout that removes web/dist still serves the API;
# only the SPA answers 503 UI_NOT_BUILT.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -f web/package.json ]; then
  if [ ! -d web/node_modules ]; then
    npm --prefix web ci
  fi
  npm --prefix web run build
fi

exec cargo run -q -p yangforge-server -- \
  --bind 127.0.0.1 \
  --port "${YANGFORGE_PORT:-4400}" \
  --static-dir web/dist \
  --fixtures-root fixtures \
  --schema fixtures/yang/sonic \
  --schema fixtures/yang/real \
  --datastore fixtures/config_db/clean.json \
  --clock-manual "$@"
