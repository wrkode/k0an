#!/usr/bin/env bash
# Run the k0an image locally on http://localhost:3003, on the kind network so it
# reaches the lab cluster with its own k0an-reader identity.
#
# Model credentials and other settings come from ./.env (see .env.example);
# nothing from your shell environment is passed through.
#
#   IMAGE=ghcr.io/wrkode/k0an-agent:dev  image to run
#   K0AN_PORT=3003                   host port for the Web UI
set -euo pipefail
cd "$(dirname "$0")/../.."
IMAGE=${IMAGE:-ghcr.io/wrkode/k0an-agent:dev}
PORT=${K0AN_PORT:-3003}

[ -f .env ] || { echo "create .env first (cp .env.example .env) and add a model credential" >&2; exit 1; }
[ -f lab/.k0an-kubeconfig ] || ./lab/scripts/k0an-kubeconfig.sh

docker rm -f k0an >/dev/null 2>&1 || true
network_args=()
docker network inspect kind >/dev/null 2>&1 && network_args=(--network kind)

docker run -d --name k0an "${network_args[@]}" \
  -p "127.0.0.1:${PORT}:3003" -p "127.0.0.1:3004:3004" \
  -v k0an-home:/home/node \
  --env-file .env \
  -e K0AN_KUBECONFIG="$(base64 < lab/.k0an-kubeconfig | tr -d '\n')" \
  "$IMAGE" >/dev/null

echo "k0an starting: http://localhost:${PORT}  (logs: docker logs -f k0an)"
echo "terminal UI:   docker exec -it k0an prism"
