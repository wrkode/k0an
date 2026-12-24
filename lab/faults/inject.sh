#!/usr/bin/env bash
# The lab's faults.
#
#   inject.sh                  the standing set (lab/faults/faults.yaml, namespace k0an-faults)
#   inject.sh clear            remove the standing set
#   inject.sh <fault>          one fault from lab/faults/one (namespace k0an-soak), or:
#                              sveltos-down (scales Sveltos' addon-controller to 0),
#                              critical-alert (fires one in the lab Alertmanager)
#   inject.sh clear <fault>    remove that one fault
#   inject.sh list             the single faults
set -euo pipefail
cd "$(dirname "$0")/../.."
CTX="kind-${LAB_NAME:-k0an-mgmt}"
k() { kubectl --context "$CTX" "$@"; }

# Faults whose controller would not set the status, or not soon: set it.
status() {
  case "$1" in
    velero-stale)
      k -n k0an-soak patch schedules.velero.io nightly-apps --type=merge \
        -p "{\"status\":{\"phase\":\"Enabled\",\"lastBackup\":\"$(date -u -v-72H +%FT%TZ 2>/dev/null || date -u -d '72 hours ago' +%FT%TZ)\"}}" >/dev/null ;;
    sveltos-unreachable)
      k -n k0an-soak patch sveltoscluster edge-07 --subresource=status --type=merge \
        -p '{"status":{"ready":false,"connectionStatus":"Down","connectionFailures":3,"failureMessage":"dial tcp: lookup edge-07.k0an-lab.invalid: no such host"}}' >/dev/null ;;
  esac
}

one() { # $1 inject|clear, $2 fault
  case "$2" in
    sveltos-down)
      if [ "$1" = inject ]; then k -n projectsveltos scale deploy/addon-controller --replicas=0 >/dev/null
      else k -n projectsveltos scale deploy/addon-controller --replicas=1 >/dev/null; fi ;;
    critical-alert)
      # Needs the lab Alertmanager (lab/scripts/alertmanager.sh up).
      if [ "$1" = inject ]; then ./lab/scripts/alertmanager.sh fire K0anSoakEtcdLatency severity=critical namespace=k0an-soak >/dev/null
      else ./lab/scripts/alertmanager.sh resolve K0anSoakEtcdLatency severity=critical namespace=k0an-soak >/dev/null; fi ;;
    *)
      local f="lab/faults/one/$2.yaml"
      [ -f "$f" ] || { echo "no such fault: $2 (inject.sh list)" >&2; exit 2; }
      if [ "$1" = inject ]; then
        k apply -f "$f" >/dev/null
        status "$2"
      else
        # Everything in the file except the shared namespace.
        k delete --ignore-not-found --wait=false -f <(awk 'BEGIN{RS="---\n"} !/kind: Namespace/ {print; print "---"}' "$f") >/dev/null
      fi ;;
  esac
  echo "$1 $2"
}

case "${1:-}" in
  "") k apply -f lab/faults/faults.yaml ;;
  clear)
    if [ -n "${2:-}" ]; then one clear "$2"
    else k delete namespace k0an-faults --ignore-not-found --wait=false; fi ;;
  list) { for f in lab/faults/one/*.yaml; do basename "$f" .yaml; done; echo sveltos-down; echo critical-alert; } ;;
  *) one inject "$1" ;;
esac
