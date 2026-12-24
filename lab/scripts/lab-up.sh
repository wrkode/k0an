#!/usr/bin/env bash
# Create the k0an lab: a kind management cluster running k0rdent (KCM, which
# brings Flux, CAPI, Sveltos, cert-manager and Velero), plus k0an's RBAC.
#
#   LAB_NAME   kind cluster name            (default k0an-mgmt)
#   LAB_CHILD  also create a plain kind cluster "k0an-child" (default 0)
#
# Needs: docker (≥ 8 GiB for the engine), kind, kubectl, helm.
set -euo pipefail
cd "$(dirname "$0")/../.."
# shellcheck disable=SC1091
source versions.env

LAB_NAME=${LAB_NAME:-k0an-mgmt}
CTX="kind-$LAB_NAME"
log() { printf '\033[1m[lab]\033[0m %s\n' "$*"; }

if ! grep -qx "$LAB_NAME" <<<"$(kind get clusters 2>/dev/null)"; then
  log "creating kind cluster $LAB_NAME"
  kind create cluster --name "$LAB_NAME" ${KIND_NODE_IMAGE:+--image "$KIND_NODE_IMAGE"} \
    --config lab/kind-mgmt.yaml --wait 120s
else
  log "kind cluster $LAB_NAME exists"
fi

log "installing k0rdent KCM $KCM_VERSION"
helm upgrade --install kcm "$KCM_CHART" --version "$KCM_VERSION" \
  --kube-context "$CTX" --namespace kcm-system --create-namespace \
  --set controller.createManagement=false --wait --timeout 15m

KCM_RELEASE="kcm-${KCM_VERSION//./-}"
log "creating the lab Management ($KCM_RELEASE, trimmed providers)"
for _ in $(seq 1 60); do
  kubectl --context "$CTX" get release "$KCM_RELEASE" >/dev/null 2>&1 && break
  sleep 5
done
sed "s/\${KCM_RELEASE}/$KCM_RELEASE/" lab/management.yaml | kubectl --context "$CTX" apply -f -

log "waiting for the Management object to be Ready (this takes several minutes)"
kubectl --context "$CTX" wait management/kcm --for=condition=Ready --timeout=30m

log "applying k0an RBAC (k0an-reader)"
kubectl --context "$CTX" apply -f deploy/rbac/k0an-reader-roles.yaml -f deploy/rbac/k0an-identity.yaml

if [ "${LAB_CHILD:-0}" = "1" ]; then
  if ! grep -qx k0an-child <<<"$(kind get clusters 2>/dev/null)"; then
    log "creating kind cluster k0an-child"
    kind create cluster --name k0an-child ${KIND_NODE_IMAGE:+--image "$KIND_NODE_IMAGE"} --wait 120s
  fi
fi

log "lab ready: kubectl --context $CTX get clusterdeployments,clustertemplates -A"
