#!/usr/bin/env bash
# End-to-end test of a k0an image in the real Prism runtime, with the scripted
# test model (lab/scripted-llm) in place of an LLM: no model credential needed.
# Runs evals/e2e-scripted.ts against a throwaway container on the kind network.
#
#   IMAGE=ghcr.io/wrkode/k0an-agent:dev   image to test
#   KEEP=1                            leave the container running afterwards
#   E2E_WEBHOOK=off                   skip the webhook checks
#
# Needs: the lab (make lab-up) with faults injected (lab/faults/inject.sh).
# With the lab Alertmanager up (lab/scripts/alertmanager.sh up) it also checks
# the fleet extension's alertmanager trigger (adds about two minutes). The
# container gets a random K0AN_ALERT_WEBHOOK_SECRET, so the k0an-alerts webhook
# and unattended runs are checked through Prism's webhook port.
set -euo pipefail
cd "$(dirname "$0")/../.."
# shellcheck source=lab/scripts/lib-k0an.sh
. lab/scripts/lib-k0an.sh
NAME=k0an-e2e
PORT=${E2E_PORT:-3023}

k0an_prepare
WEBHOOK_PORT_HOST=${E2E_WEBHOOK_PORT:-3024}
E2E_WEBHOOK_SECRET=$(openssl rand -hex 16)
export E2E_WEBHOOK_SECRET
args=(-e K0AN_WRITE_TOOLS=on)
webhook=""
if [ "${E2E_WEBHOOK:-on}" != off ]; then
  args+=(-e K0AN_ALERT_WEBHOOK_SECRET="$E2E_WEBHOOK_SECRET" -p "127.0.0.1:$WEBHOOK_PORT_HOST:3004")
  webhook="--webhook http://127.0.0.1:$WEBHOOK_PORT_HOST"
fi
am=""
if curl -fsS "127.0.0.1:${ALERTMANAGER_PORT:-9093}/-/ready" >/dev/null 2>&1; then
  args+=(-e K0AN_ALERTMANAGER_URL=http://k0an-alertmanager:9093)
  am="--alertmanager http://127.0.0.1:${ALERTMANAGER_PORT:-9093}"
fi
cleanup() { [ "${KEEP:-}" = 1 ] || docker rm -f "$NAME" >/dev/null 2>&1 || true; }
trap cleanup EXIT
k0an_start "$NAME" "$PORT" "${args[@]}"

# shellcheck disable=SC2086
node evals/e2e-scripted.ts --url "http://127.0.0.1:$PORT" $webhook $am
