#!/usr/bin/env bash
# deploy/rbac is the source of the k0an roles; the chart carries copies in
# charts/k0an/files. Run with --check in CI to fail on drift.
set -euo pipefail
cd "$(dirname "$0")/.."
for f in k0an-reader-roles.yaml k0an-child-access.yaml k0an-operator.yaml; do
  if [ "${1:-}" = "--check" ]; then
    cmp -s "deploy/rbac/$f" "charts/k0an/files/$f" || { echo "charts/k0an/files/$f is out of date: run scripts/sync-chart-rbac.sh" >&2; exit 1; }
  else
    cp "deploy/rbac/$f" "charts/k0an/files/$f"
  fi
done
