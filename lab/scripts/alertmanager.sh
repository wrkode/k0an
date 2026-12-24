#!/usr/bin/env bash
# A lab Alertmanager on the kind network, for the fleet extension's poll trigger
# (K0AN_ALERTMANAGER_URL=http://k0an-alertmanager:9093 from a k0an container on
# that network). Alerts are posted to its API as a Prometheus would.
#
#   alertmanager.sh up | down
#   alertmanager.sh fire <alertname> [label=value ...]   firing for two hours
#   alertmanager.sh resolve <alertname> [label=value ...]
#   alertmanager.sh list
set -euo pipefail
cd "$(dirname "$0")/../.."
# shellcheck disable=SC1091
. ./versions.env
NAME=k0an-alertmanager
PORT=${ALERTMANAGER_PORT:-9093}
URL="http://127.0.0.1:$PORT"

post() { # $1 endsAt, $2 alertname, $3 startsAt ("" to leave it to Alertmanager), rest labels
  local ends=$1 name=$2 starts=$3; shift 3
  local labels
  labels=$(jq -n --arg n "$name" '{alertname: $n}')
  for kv in "$@"; do
    labels=$(jq --arg k "${kv%%=*}" --arg v "${kv#*=}" '. + {($k): $v}' <<<"$labels")
  done
  # Without startsAt, Alertmanager takes endsAt as the start: a firing alert
  # would start two hours from now.
  jq -n --argjson l "$labels" --arg e "$ends" --arg s "$starts" --arg n "$name" \
    '[{labels: $l, annotations: {summary: ("Lab alert " + $n)}, endsAt: $e, generatorURL: "http://lab/alerts"}
      + (if $s == "" then {} else {startsAt: $s} end)]' |
    curl -fsS -X POST -H 'Content-Type: application/json' --data-binary @- "$URL/api/v2/alerts"
}

iso() { date -u -v"$1" +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || date -u -d "$2" +%Y-%m-%dT%H:%M:%SZ; }

case "${1:-}" in
  up)
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker run -d --name "$NAME" --network kind -p "127.0.0.1:$PORT:9093" "$ALERTMANAGER_IMAGE" >/dev/null
    for _ in $(seq 1 30); do curl -fsS "$URL/-/ready" >/dev/null 2>&1 && break; sleep 1; done
    curl -fsS "$URL/-/ready" >/dev/null
    echo "Alertmanager at $URL (from the kind network: http://$NAME:9093)"
    ;;
  down) docker rm -f "$NAME" >/dev/null 2>&1 || true ;;
  fire) shift; n=$1; shift; post "$(iso +2H '+2 hours')" "$n" "$(iso +0S 'now')" "$@" ;;
  resolve) shift; n=$1; shift; post "$(iso +0S 'now')" "$n" "" "$@" ;;
  list) curl -fsS "$URL/api/v2/alerts?active=true" | jq -r '.[] | "\(.labels.alertname) \(.fingerprint) \(.startsAt)"' ;;
  *) sed -n '2,10p' "$0"; exit 2 ;;
esac
