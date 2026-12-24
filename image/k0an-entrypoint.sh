#!/bin/sh
# k0an entrypoint: prepares the k0an bundle, then hands over to Prism's start.sh.
#
# Prism keeps skills and plugins under its data dir, which lives on the persistent
# volume at /home/node. A volume hides anything the image put there, so k0an ships
# its bundle read-only under /opt/k0an and syncs it in on every boot:
#
#   * A folder k0an put there carries a .k0an-managed marker holding a digest of
#     its contents. When the digest in the image differs, the folder is replaced
#     whole, so an upgrade of the image upgrades the skill or plugin.
#   * A folder without the marker belongs to the person or the agent; it is never
#     touched, even when it has the same name as one of k0an's (theirs wins).
#   * A managed folder that the new image no longer ships is removed.
#
# It also turns cluster access given as environment variables into a kubeconfig
# (see write_kubeconfig), because on Mirantis Agent Platform a credential reaches
# the sandbox only as a placeholder that the egress proxy swaps in request headers:
# a bearer token in a kubeconfig works that way, a client certificate does not.
#
# Set K0AN_SYNC=off to skip the sync (for example while developing a skill in place).

set -eu

K0AN_HOME=${K0AN_HOME:-/opt/k0an}
log() { echo "k0an: $*"; }
warn() { echo "k0an: $*" >&2; }

# Same data-dir rule as Prism's start.sh, so both agree on where skills live.
if [ -z "${PRISM_DATA_DIR:-}" ]; then
  if mountpoint -q /data 2>/dev/null; then
    PRISM_DATA_DIR=/data
  else
    PRISM_DATA_DIR="$HOME/.prism"
  fi
fi
export PRISM_DATA_DIR
mkdir -p "$PRISM_DATA_DIR"

marker() { cat "$1/.k0an-managed" 2>/dev/null || true; }

# sync_kind <source dir> <target dir>
sync_kind() {
  src=$1
  dst=$2
  [ -d "$src" ] || return 0
  mkdir -p "$dst"

  for item in "$src"/*/; do
    [ -d "$item" ] || continue
    name=$(basename "$item")
    target="$dst/$name"
    want=$(marker "$item")
    if [ -e "$target" ] || [ -L "$target" ]; then
      have=$(marker "$target")
      if [ -z "$have" ]; then
        warn "kept $target: it is not k0an's (no .k0an-managed marker), so k0an's $name is not installed"
        continue
      fi
      [ "$have" = "$want" ] && continue
    fi
    staging="$dst/.k0an-staging-$name"
    rm -rf "$staging"
    cp -R "$item" "$staging"
    if [ -e "$target" ]; then
      old="$dst/.k0an-old-$name"
      rm -rf "$old"
      mv "$target" "$old"
      mv "$staging" "$target"
      rm -rf "$old"
      log "updated $target"
    else
      mv "$staging" "$target"
      log "installed $target"
    fi
  done

  # Remove what k0an installed earlier and no longer ships.
  for target in "$dst"/*/; do
    [ -d "$target" ] || continue
    name=$(basename "$target")
    [ -n "$(marker "$target")" ] || continue
    [ -d "$src/$name" ] && continue
    rm -rf "$target"
    log "removed $target, no longer part of k0an"
  done
}

if [ "${K0AN_SYNC:-on}" != "off" ]; then
  # Prism reads PRISM_SKILLS_DIR / PRISM_PLUGINS_DIR when set; sync to the same place.
  sync_kind "$K0AN_HOME/skills" "${PRISM_SKILLS_DIR:-$PRISM_DATA_DIR/skills}"
  sync_kind "$K0AN_HOME/plugins" "${PRISM_PLUGINS_DIR:-$PRISM_DATA_DIR/plugins}"
else
  log "bundle sync is off (K0AN_SYNC=off)"
fi

# write_console_plugin: when K0AN_CONSOLE_URL and K0AN_CONSOLE_TOKEN are set,
# connect k0an to the k0rdent console's MCP endpoint (its RBAC-scoped k0rdent
# tools). mcp.json cannot read variables, so the plugin is written here. On
# Mirantis Agent Platform the token is a placeholder the egress proxy replaces,
# so no real credential is written to disk. The folder is k0an-managed: the next
# boot's sync removes it when the variables are gone.
write_console_plugin() {
  dst="${PRISM_PLUGINS_DIR:-$PRISM_DATA_DIR/plugins}/k0an-console"
  [ -n "${K0AN_CONSOLE_URL:-}" ] && [ -n "${K0AN_CONSOLE_TOKEN:-}" ] || return 0
  mkdir -p "$dst"
  umask 077
  cat > "$dst/plugin.json" <<JSON
{
  "\$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json",
  "name": "k0an-console",
  "displayName": "k0rdent console tools",
  "version": "0.1.0",
  "description": "The k0rdent console's MCP tools (RBAC-scoped to the token's user), used by k0an when a console is installed."
}
JSON
  cat > "$dst/mcp.json" <<JSON
{
  "\$schema": "https://agent-plugins.org/schemas/1.1.0/mcp.schema.json",
  "mcpServers": {
    "console": {
      "type": "streamable-http",
      "url": "${K0AN_CONSOLE_URL%/}/mcp",
      "headers": { "Authorization": "Bearer ${K0AN_CONSOLE_TOKEN}" }
    }
  }
}
JSON
  echo "console" > "$dst/.k0an-managed"
  log "connected the k0rdent console at $K0AN_CONSOLE_URL"
}
write_console_plugin

# write_kubeconfig: build a kubeconfig from K0AN_KUBECONFIG (a whole kubeconfig,
# raw or base64) or from K0AN_KUBE_SERVER + K0AN_KUBE_TOKEN (+ K0AN_KUBE_CA_DATA,
# base64 PEM). An operator's own KUBECONFIG wins over both.
write_kubeconfig() {
  [ -z "${KUBECONFIG:-}" ] || { log "using KUBECONFIG=$KUBECONFIG"; return 0; }
  kube_dir="$PRISM_DATA_DIR/kube"
  out="$kube_dir/config"
  if [ -n "${K0AN_KUBECONFIG:-}" ]; then
    mkdir -p "$kube_dir"
    umask 077
    case "$K0AN_KUBECONFIG" in
      *apiVersion*) printf '%s\n' "$K0AN_KUBECONFIG" > "$out" ;;
      *) printf '%s' "$K0AN_KUBECONFIG" | base64 -d > "$out" ;;
    esac
  elif [ -n "${K0AN_KUBE_SERVER:-}" ] && [ -n "${K0AN_KUBE_TOKEN:-}" ]; then
    mkdir -p "$kube_dir"
    umask 077
    name=${K0AN_KUBE_CONTEXT:-management}
    {
      echo "apiVersion: v1"
      echo "kind: Config"
      echo "clusters:"
      echo "- name: $name"
      echo "  cluster:"
      echo "    server: $K0AN_KUBE_SERVER"
      if [ -n "${K0AN_KUBE_CA_DATA:-}" ]; then
        echo "    certificate-authority-data: $K0AN_KUBE_CA_DATA"
      fi
      echo "users:"
      echo "- name: k0an"
      echo "  user:"
      echo "    token: $K0AN_KUBE_TOKEN"
      echo "contexts:"
      echo "- name: $name"
      echo "  context: {cluster: $name, user: k0an}"
      echo "current-context: $name"
    } > "$out"
  else
    return 0
  fi
  KUBECONFIG=$out
  export KUBECONFIG
  log "wrote cluster access to $out"
}
write_kubeconfig

# install_extensions: once the runtime answers, install each bundled Prism
# extension (.wasm) that is missing or changed. Installing enables it. An
# extension the owner disabled stays disabled until the image ships a new build
# of it. Runs in the background so the runtime starts at once.
install_extensions() {
  dir="$K0AN_HOME/extensions"
  state="$PRISM_DATA_DIR/.k0an-extensions"
  [ -d "$dir" ] || return 0
  mkdir -p "$state"
  url="http://127.0.0.1:${PORT:-3003}"
  for _ in $(seq 1 120); do
    curl -fsS "$url/health" >/dev/null 2>&1 && break
    sleep 1
  done
  for wasm in "$dir"/*.wasm; do
    [ -f "$wasm" ] || continue
    name=$(basename "$wasm" .wasm)
    sum=$(sha256sum "$wasm" | cut -c1-64)
    [ "$(cat "$state/$name.sha256" 2>/dev/null)" = "$sum" ] && continue
    if curl -fsS -X POST -H 'Content-Type: application/wasm' --data-binary "@$wasm" "$url/agents/extensions" >/dev/null; then
      echo "$sum" > "$state/$name.sha256"
      log "installed extension $name"
    else
      warn "could not install extension $name; see the Extensions page"
    fi
  done
}
if [ "${K0AN_SYNC:-on}" != "off" ]; then
  install_extensions &
fi

# provision_alert_webhook: with K0AN_ALERT_WEBHOOK_SECRET set, turn on Prism's
# webhook receiver (port 3004) and make sure the subscription k0an-alerts exists,
# so an Alertmanager (KOF's or another) can post alerts with
#   Authorization: Bearer <secret>
# to /agents/webhooks/k0an-alerts and each alert group starts a read-only
# investigation. The prompt is set when the subscription is created; after that
# it is the owner's to edit. The secret is set on every boot, so rotating it is
# a matter of changing the variable. K0AN_ALERT_WEBHOOK_DELIVER picks where runs
# may post (all, chat, slack, teams; default all).
provision_alert_webhook() {
  secret=${K0AN_ALERT_WEBHOOK_SECRET:-}
  [ -n "$secret" ] || return 0
  url="http://127.0.0.1:${PORT:-3003}"
  name=k0an-alerts
  for _ in $(seq 1 120); do
    curl -fsS "$url/health" >/dev/null 2>&1 && break
    sleep 1
  done
  if ! curl -fsS -X PATCH -H 'Content-Type: application/json' -d '{"enabled":true}' \
      "$url/agents/webhooks/receiver" >/dev/null; then
    warn "could not turn on the webhook receiver; see the Webhooks page"
    return 0
  fi
  subs=$(curl -fsS "$url/agents/webhook-subscriptions") || { warn "could not list webhook subscriptions"; return 0; }
  id=$(printf '%s' "$subs" | jq -r --arg n "$name" \
    '(if type == "array" then . else (.subscriptions // .items // []) end)[] | select(.name == $n) | .id' | head -1)
  auth=$(jq -n --arg s "$secret" '{authType: "token", authHeader: "Authorization", authPrefix: "Bearer", secret: $s}')
  if [ -n "$id" ]; then
    if printf '%s' "$auth" | curl -fsS -X PATCH -H 'Content-Type: application/json' --data-binary @- \
        "$url/agents/webhook-subscriptions/$id" >/dev/null; then
      log "webhook $name: secret set"
    else
      warn "could not update webhook $name"
    fi
    return 0
  fi
  body=$(jq -n --argjson a "$auth" --rawfile p "$K0AN_HOME/webhooks/$name.md" \
    --arg d "${K0AN_ALERT_WEBHOOK_DELIVER:-all}" --arg n "$name" \
    '$a + {name: $n, description: "Alertmanager alerts: a read-only investigation per alert group (k0an)", prompt: $p, deliverTo: $d}')
  if printf '%s' "$body" | curl -fsS -X POST -H 'Content-Type: application/json' --data-binary @- \
      "$url/agents/webhook-subscriptions" >/dev/null; then
    log "webhook $name created: POST /agents/webhooks/$name on port ${WEBHOOK_PORT:-3004}"
  else
    warn "could not create webhook $name; see the Webhooks page"
  fi
}
provision_alert_webhook &
# The runtime gives the model's shell and plugin servers its whole environment;
# the secret has done its job (the background job above keeps its own copy).
unset K0AN_ALERT_WEBHOOK_SECRET

cd /app
exec ./start.sh
