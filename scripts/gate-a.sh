#!/usr/bin/env bash
# Runs every Gate A command for the tree that exists: the Rust gates, the
# static scans, the corpus checks, and, once they land, the web and compose
# gates. The web and compose blocks are guarded by their manifests so S3 and S4
# can land those trees without editing this script first.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace
PROPTEST_CASES=2000 cargo test --workspace --features proptest-corpus
bash scripts/check-no-panics.sh
bash scripts/check-no-any.sh
node scripts/check-motion-props.mjs
cargo run -q -p yangforge-fixtures --bin gen-fixtures -- --out fixtures --check
cargo run -q -p yangforge-fixtures --bin verify-yang -- --dir fixtures/yang
cargo run -q -p yangforge-fixtures --bin verify-bindings -- --dir fixtures
cargo run -q -p yangforge-fixtures --bin gen-schema -- --out fixtures --check
cargo run -q -p yangforge-fixtures --bin gen-config-db -- --out fixtures --check
cargo run -q -p yangforge-fixtures --bin gen-golden -- --out fixtures --check

if [ -f web/package.json ]; then
  if [ ! -d web/node_modules ]; then
    echo "web/node_modules is missing; installing the locked web dependencies" >&2
    npm --prefix web ci
  fi
  npm --prefix web run typecheck
  npm --prefix web run lint
  npm --prefix web run check:no-any
  npm --prefix web run test
  npm --prefix web run build
else
  echo "gate-a: web/package.json is absent; skipping the web gates"
fi

if [ -f docker/compose.yaml ]; then
  if ! command -v docker >/dev/null 2>&1; then
    echo "Gate A requires Docker: docker/compose.yaml is present" >&2
    exit 1
  fi
  project=yangforge
  compose=(docker compose -p "$project" -f docker/compose.yaml)
  teardown() {
    status=$?
    echo "gate-a: tearing down the compose project" >&2
    "${compose[@]}" down -v --remove-orphans >/dev/null 2>&1 || true
    exit "$status"
  }
  trap teardown EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  "${compose[@]}" build
  # The integration client is behind the test profile; build it explicitly so
  # a stale local image can never answer for the current source.
  "${compose[@]}" --profile test build
  "${compose[@]}" up -d --wait
  "${compose[@]}" run --rm integration
  "${compose[@]}" down -v --remove-orphans

  if docker ps -a --format '{{.Names}}' | grep -q "^${project}[-_]"; then
    echo "gate-a: compose left containers behind" >&2
    exit 1
  fi
  if docker network ls --format '{{.Name}}' | grep -q "^${project}"; then
    echo "gate-a: compose left a network behind" >&2
    exit 1
  fi
  if docker volume ls --format '{{.Name}}' | grep -q "^${project}_"; then
    echo "gate-a: compose left a volume behind" >&2
    exit 1
  fi
  trap - EXIT
else
  echo "gate-a: docker/compose.yaml is absent; skipping the compose gates"
fi

echo "gate-a: PASS"
