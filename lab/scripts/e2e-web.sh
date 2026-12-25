#!/usr/bin/env bash
# k0an's browser tests (e2e/, Gherkin with playwright-bdd) against a throwaway
# k0an container on the lab, with the scripted test model: no model credential.
#
#   IMAGE=ghcr.io/wrkode/k0an-agent:dev   image to test
#   KEEP=1                            leave the container running afterwards
#   any arguments go to playwright test (e.g. --headed, --grep "Fleet")
#
# Needs the lab (make lab-up) with faults injected (lab/faults/inject.sh), and
# once: (cd e2e && npm ci && npx playwright install chromium --only-shell).
set -euo pipefail
cd "$(dirname "$0")/../.."
# shellcheck source=lab/scripts/lib-k0an.sh
. lab/scripts/lib-k0an.sh
NAME=k0an-e2e-web
PORT=${E2E_WEB_PORT:-3043}
HOOK_PORT=${E2E_WEB_WEBHOOK_PORT:-3044}
SECRET=$(openssl rand -hex 16)

k0an_prepare
cleanup() { [ "${KEEP:-}" = 1 ] || docker rm -f "$NAME" >/dev/null 2>&1 || true; }
trap cleanup EXIT
k0an_start "$NAME" "$PORT" -e K0AN_WRITE_TOOLS=on \
  -e K0AN_ALERT_WEBHOOK_SECRET="$SECRET" -p "127.0.0.1:$HOOK_PORT:3004"

cd e2e
K0AN_URL="http://127.0.0.1:$PORT" K0AN_WEBHOOK_URL="http://127.0.0.1:$HOOK_PORT" \
  K0AN_WEBHOOK_SECRET="$SECRET" LAB_CONTEXT="$CTX" \
  npx bddgen && K0AN_URL="http://127.0.0.1:$PORT" K0AN_WEBHOOK_URL="http://127.0.0.1:$HOOK_PORT" \
  K0AN_WEBHOOK_SECRET="$SECRET" LAB_CONTEXT="$CTX" npx playwright test "$@"
