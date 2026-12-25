#!/usr/bin/env bash
# Soak test of a k0an image (evals/soak-scripted.ts): faults come and go, the
# fleet is swept every minute, lab alerts fire and resolve, and the container is
# replaced halfway through on the same volume. The scripted test model stands
# in for the LLM, so it needs no credential.
#
#   IMAGE=ghcr.io/wrkode/k0an-agent:dev   image to test
#   MINUTES=30                        length (a 72 h soak: MINUTES=4320)
#   SWEEP=60                          seconds between sweeps
#   KEEP=1                            leave the container and volume afterwards
#
# Needs: the lab (make lab-up). Uses the lab Alertmanager when it is up
# (lab/scripts/alertmanager.sh up). Leaves the single faults cleared.
set -euo pipefail
cd "$(dirname "$0")/../.."
# shellcheck source=lab/scripts/lib-k0an.sh
. lab/scripts/lib-k0an.sh
NAME=k0an-soak
VOLUME=k0an-soak-home
PORT=${SOAK_PORT:-3033}
AM_PORT=${ALERTMANAGER_PORT:-9093}

start() {
  local args=(-v "$VOLUME:/home/node")
  if curl -fsS "127.0.0.1:$AM_PORT/-/ready" >/dev/null 2>&1; then
    args+=(-e K0AN_ALERTMANAGER_URL=http://k0an-alertmanager:9093)
  fi
  k0an_start "$NAME" "$PORT" "${args[@]}"
}

# Called by the soak, halfway: replace the container, keep the volume.
if [ "${1:-}" = --restart ]; then
  start
  exit 0
fi

k0an_prepare
docker rm -f "$NAME" >/dev/null 2>&1 || true
docker volume rm "$VOLUME" >/dev/null 2>&1 || true
cleanup() {
  for f in $(./lab/faults/inject.sh list); do ./lab/faults/inject.sh clear "$f" >/dev/null 2>&1 || true; done
  if [ "${KEEP:-}" != 1 ]; then
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker volume rm "$VOLUME" >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT
start

am=()
curl -fsS "127.0.0.1:$AM_PORT/-/ready" >/dev/null 2>&1 && am=(--alertmanager "http://127.0.0.1:$AM_PORT")
node evals/soak-scripted.ts --url "http://127.0.0.1:$PORT" --minutes "${MINUTES:-30}" --sweep "${SWEEP:-60}" \
  --restart "./lab/scripts/soak.sh --restart" ${am[@]+"${am[@]}"}
