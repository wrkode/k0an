#!/usr/bin/env bash
# Boot the k0an image with no model credential and check what must hold before
# any model is involved: the runtime is healthy, the agent is named k0an and
# starts from k0an's seed documents, the bundle synced, the CLIs are present,
# and a second boot keeps a person's own skill while updating k0an's.
set -euo pipefail
IMAGE=${1:-ghcr.io/wrkode/k0an-agent:dev}
NAME=k0an-smoke-$$
VOL=k0an-smoke-$$
PORT=${SMOKE_PORT:-13013}
fail() { echo "FAIL: $*" >&2; docker logs "$NAME" 2>&1 | tail -40 >&2 || true; exit 1; }
cleanup() { docker rm -f "$NAME" >/dev/null 2>&1 || true; docker volume rm "$VOL" >/dev/null 2>&1 || true; }
trap cleanup EXIT

start() {
  docker rm -f "$NAME" >/dev/null 2>&1 || true
  docker run -d --name "$NAME" -p "127.0.0.1:$PORT:3003" -v "$VOL:/home/node" -e DO_NOT_TRACK=1 "$IMAGE" >/dev/null
  for _ in $(seq 1 60); do
    curl -fsS "localhost:$PORT/health" >/dev/null 2>&1 && return 0
    sleep 1
  done
  fail "runtime did not become healthy"
}

echo "== CLIs"
docker run --rm --entrypoint sh "$IMAGE" -c \
  'for b in kubectl helm k0sctl clusterctl flux velero oras sveltosctl mkectl k0an-mcp k0an-hook k0an-docs; do command -v $b >/dev/null || { echo "missing $b"; exit 1; }; done' \
  || fail "CLI missing"

echo "== docs bundles and k0an-mcp tools"
docs=$(docker run --rm --entrypoint k0an-docs "$IMAGE" list) || fail "no docs bundles: $docs"
for p in k0rdent k0s k0smotron cluster-api sveltos mke msr; do
  grep -q "^$p " <<<"$docs" || fail "docs bundle $p missing: $docs"
done
docker run --rm --entrypoint test "$IMAGE" -f /opt/k0an/docs/NOTICE || fail "docs NOTICE missing"
tools=$(docker run --rm -i -e K0AN_WRITE_TOOLS=on --entrypoint sh "$IMAGE" -c '
  printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"smoke\",\"version\":\"0\"}}}" \
    "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}" \
    "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"search_docs\",\"arguments\":{\"query\":\"ClusterDeployment availableUpgrades\"}}}" \
    "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\",\"params\":{}}" | (cat; sleep 5) | k0an-mcp 2>/dev/null')
found=$(grep '"id":2' <<<"$tools" || true)
grep -q 'docs.k0rdent.io' <<<"$found" || fail "search_docs found nothing: ${found:0:400}"
listed=$(grep '"id":3' <<<"$tools" || true)
for t in search_docs list_docs msr_status list_alerts restart_workload_check apply_change; do
  grep -q "\"$t\"" <<<"$listed" || fail "k0an-mcp tool $t missing"
done
echo "docs and tools ok"

echo "== hook refuses secret exposure"
deny=$(docker run --rm -i --entrypoint k0an-hook "$IMAGE" <<<'{"hook_event_name":"PreToolUse","tool_name":"shell_exec","tool_input":{"command":"kubectl get secret x -o yaml"}}')
grep -q '"decision":"deny"' <<<"$deny" || fail "hook did not deny: $deny"
allow=$(docker run --rm -i --entrypoint k0an-hook "$IMAGE" <<<'{"hook_event_name":"PreToolUse","tool_name":"shell_exec","tool_input":{"command":"kubectl get pods -A"}}')
[ -z "$allow" ] || fail "hook should stay silent on a read: $allow"
echo "hook ok"

echo "== first boot"
start
details=$(curl -fsS "localhost:$PORT/agents/details")
jq -e '.agent | .name == "k0an" and (.soulMd | contains("k0an")) and (.agentMd | contains("k0rdent"))' \
  <<<"$details" >/dev/null || fail "identity check: agent is not k0an or not seeded from k0an's documents"
echo "identity ok"

skills=$(curl -fsS "localhost:$PORT/agents/skills")
grep -q '"k0an-' <<<"$skills" || fail "k0an skills not listed: $skills"
plugins=$(curl -fsS "localhost:$PORT/agents/plugins")
grep -q '"k0an"' <<<"$plugins" || fail "k0an plugin not listed: $plugins"
grep -q '"cluster"' <<<"$plugins" || fail "k0an plugin's MCP server not listed: $plugins"
echo "bundle ok"

echo "== guard and fleet extensions installed and enabled"
enabled='(if type == "array" then . else (.extensions // .items // []) end) | map(select((.id == "k0an-guard" or .id == "k0an-fleet") and .enabled == true)) | length == 2'
for _ in $(seq 1 60); do
  exts=$(curl -fsS "localhost:$PORT/agents/extensions")
  jq -e "$enabled" <<<"$exts" >/dev/null && break
  sleep 2
done
jq -e "$enabled" <<<"$exts" >/dev/null || fail "k0an-guard and k0an-fleet not both installed and enabled: $exts"
echo "extensions ok"

echo "== second boot keeps the person's skill and resyncs k0an's"
docker exec "$NAME" sh -c '
  mkdir -p ~/.prism/skills/my-own && printf -- "---\nname: my-own\ndescription: mine\n---\nhi\n" > ~/.prism/skills/my-own/SKILL.md
  d=$(ls -d ~/.prism/skills/k0an-*/ | head -1); echo stale > "$d/.k0an-managed"; echo "$d" > /tmp/stale'
stale=$(docker exec "$NAME" cat /tmp/stale)
docker restart "$NAME" >/dev/null
for _ in $(seq 1 60); do curl -fsS "localhost:$PORT/health" >/dev/null 2>&1 && break; sleep 1; done
docker exec "$NAME" test -f /home/node/.prism/skills/my-own/SKILL.md || fail "person's skill was removed"
[ "$(docker exec "$NAME" cat "$stale/.k0an-managed")" != "stale" ] || fail "k0an skill was not resynced"
grep -q "k0an: updated" <<<"$(docker logs "$NAME" 2>&1)" || fail "no resync logged"
echo "sync ok"
echo "PASS"
