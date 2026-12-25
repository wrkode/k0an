# Sourced by e2e.sh and soak.sh: run a k0an container on the kind network with
# the scripted test model (lab/scripted-llm) in place of an LLM.
# shellcheck shell=bash

IMAGE=${IMAGE:-ghcr.io/wrkode/k0an-agent:dev}
LAB_NAME=${LAB_NAME:-k0an-mgmt}
CTX="kind-$LAB_NAME"
WASM=lab/scripted-llm/target/wasm32-wasip2/release/scripted_llm.wasm

# Builds the test model, writes k0an's lab kubeconfig, and binds k0an-operator
# in k0an-faults only, so applied changes can succeed there and nowhere else.
k0an_prepare() {
  (cd lab/scripted-llm && cargo build --release --target wasm32-wasip2 -q)
  ./lab/scripts/k0an-kubeconfig.sh >/dev/null
  kubectl --context "$CTX" apply -f deploy/rbac/k0an-operator.yaml >/dev/null
  kubectl --context "$CTX" -n k0an-faults create rolebinding k0an-operator \
    --clusterrole=k0an-operator --serviceaccount=k0an:k0an --dry-run=client -o yaml |
    kubectl --context "$CTX" apply -f - >/dev/null
}

# k0an_start NAME PORT [docker run args...]: starts the container, installs the
# test model, and waits for k0an-guard, k0an-fleet and scripted-llm.
k0an_start() {
  local name=$1 port=$2; shift 2
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker run -d --name "$name" --network kind -p "127.0.0.1:${port}:3003" \
    -e LLM_PROVIDER=extension:scripted \
    -e TOOL_RISK_GATE_MODE=off \
    -e K0AN_KUBECONFIG="$(base64 < lab/.k0an-kubeconfig | tr -d '\n')" \
    "$@" "$IMAGE" >/dev/null
  for _ in $(seq 1 90); do curl -fsS "127.0.0.1:$port/health" >/dev/null 2>&1 && break; sleep 1; done
  curl -fsS -X POST -H 'Content-Type: application/wasm' --data-binary "@$WASM" \
    "127.0.0.1:$port/agents/extensions" >/dev/null
  local n=0
  for _ in $(seq 1 60); do
    n=$(curl -fsS "127.0.0.1:$port/agents/extensions" | jq '[(if type == "array" then . else (.extensions // .items // []) end)[] | select(.enabled == true) | .id] | map(select(. == "k0an-guard" or . == "k0an-fleet" or . == "scripted-llm")) | length')
    [ "$n" = 3 ] && return 0
    sleep 2
  done
  echo "extensions not ready: $(curl -fsS "127.0.0.1:$port/agents/extensions")" >&2
  return 1
}
