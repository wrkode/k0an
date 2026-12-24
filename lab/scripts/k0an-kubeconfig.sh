#!/usr/bin/env bash
# Write a kubeconfig for k0an's own identity (ServiceAccount k0an in namespace
# k0an, bound to k0an-reader) to lab/.k0an-kubeconfig. It uses a bearer token,
# the form Mirantis Agent Platform can inject, and the cluster's in-Docker
# address, so a k0an container on the "kind" network reaches it.
#
#   ROLE=operator   also bind k0an-operator (write access)
set -euo pipefail
cd "$(dirname "$0")/../.."
LAB_NAME=${LAB_NAME:-k0an-mgmt}
CTX="kind-$LAB_NAME"
OUT=lab/.k0an-kubeconfig
DURATION=${DURATION:-24h}

kubectl --context "$CTX" apply -f deploy/rbac/k0an-reader-roles.yaml -f deploy/rbac/k0an-identity.yaml >/dev/null
if [ "${ROLE:-reader}" = "operator" ]; then
  kubectl --context "$CTX" apply -f deploy/rbac/k0an-operator.yaml >/dev/null
  # Lab only: bound cluster-wide. In real deployments bind it per namespace.
  kubectl --context "$CTX" create clusterrolebinding k0an-operator-lab \
    --clusterrole=k0an-operator --serviceaccount=k0an:k0an \
    --dry-run=client -o yaml | kubectl --context "$CTX" apply -f - >/dev/null
fi

token=$(kubectl --context "$CTX" -n k0an create token k0an --duration "$DURATION")
ca=$(kubectl --context "$CTX" config view --raw --minify -o jsonpath='{.clusters[0].cluster.certificate-authority-data}')
server="https://${LAB_NAME}-control-plane:6443"

umask 077
cat > "$OUT" <<EOF
apiVersion: v1
kind: Config
clusters:
- name: $LAB_NAME
  cluster:
    server: $server
    certificate-authority-data: $ca
users:
- name: k0an
  user:
    token: $token
contexts:
- name: $LAB_NAME
  context: {cluster: $LAB_NAME, user: k0an}
current-context: $LAB_NAME
EOF
echo "wrote $OUT (server $server, token valid $DURATION)"
