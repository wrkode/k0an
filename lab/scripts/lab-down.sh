#!/usr/bin/env bash
# Delete the k0an lab clusters and the local k0an container.
set -euo pipefail
LAB_NAME=${LAB_NAME:-k0an-mgmt}
docker rm -f k0an >/dev/null 2>&1 || true
for c in "$LAB_NAME" k0an-child; do
  if grep -qx "$c" <<<"$(kind get clusters 2>/dev/null)"; then
    kind delete cluster --name "$c"
  fi
done
