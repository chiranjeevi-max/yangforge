#!/usr/bin/env bash
# Serves the production workbench for Playwright on loopback 4473. The server
# is the Rust binary, not the Vite dev server, so the tests exercise the same
# static path the container does.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f web/package.json ]; then
  echo "serve-e2e: web/package.json is absent; cannot serve the workbench" >&2
  exit 1
fi
if [ ! -d web/node_modules ]; then
  npm --prefix web ci
fi
if [ ! -f web/dist/index.html ] || \
   [ -n "$(find web/src web/index.html web/vite.config.ts -newer web/dist/index.html -print -quit)" ]; then
  npm --prefix web run build
fi

cargo build -q -p yangforge-server

exec ./target/debug/yangforge-server \
  --bind 127.0.0.1 \
  --port 4473 \
  --allowed-host 127.0.0.1:4473 \
  --static-dir web/dist \
  --fixtures-root fixtures \
  --schema fixtures/yang/sonic \
  --schema fixtures/yang/real \
  --schema fixtures/yang/openconfig \
  --datastore fixtures/config_db/clean.json \
  --clock-manual
