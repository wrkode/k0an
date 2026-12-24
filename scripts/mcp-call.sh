#!/usr/bin/env bash
# Call one tool of an MCP stdio server, for testing k0an-mcp by hand:
#   scripts/mcp-call.sh <server binary> <tool> ['<json arguments>']
#   scripts/mcp-call.sh target/debug/k0an-mcp list_problems '{"context":"kind-k0an-mgmt"}'
#   scripts/mcp-call.sh target/debug/k0an-mcp --list
set -euo pipefail
bin=$1 tool=$2 args=${3:-'{}'}
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"mcp-call","version":"0"}}}'
inited='{"jsonrpc":"2.0","method":"notifications/initialized"}'
if [ "$tool" = "--list" ]; then
  call='{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
else
  call="{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"$tool\",\"arguments\":$args}}"
fi
{ printf '%s\n%s\n%s\n' "$init" "$inited" "$call"; sleep "${MCP_WAIT:-20}"; } | "$bin" | grep '"id":2' | head -1 |
  if [ "$tool" = "--list" ]; then jq -r '.result.tools[] | "\(.name)\t\(.annotations.readOnlyHint // false)"'
  else jq -r '.result.content[]?.text // .result // .error'; fi
