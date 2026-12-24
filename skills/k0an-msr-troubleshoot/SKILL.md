---
name: k0an-msr-troubleshoot
description: Mirantis Secure Registry (MSR 4, Harbor-based; also MSR 3/2 basics) problems — registry unhealthy, image pull/push failures (401/403/404/500, x509), replication failing, storage full or garbage collection, vulnerability scanning (Trivy) stuck, certificate rotation.
---

# Mirantis Secure Registry

**Fastest path:** `msr_status` reads, in one call, component health, TLS, volume and content storage, projects near their quota, failed replication runs, garbage collection, backed-up job queues and unhealthy replication endpoints (the URL defaults to `K0AN_MSR_URL`). Without the operator's read-only robot account (`K0AN_MSR_AUTH`) it reports health only — `msr_health`. `search_docs` with `product: msr` for procedures (replication rules, GC, certificate rotation, HA install).

MSR 4 is based on Harbor and runs on Kubernetes (usually its own namespace, e.g. `msr`): core, portal, registry, jobservice, database (PostgreSQL), redis, trivy, and an ingress/LoadBalancer in front.

1. **Health endpoint (no credentials needed).**
   `curl -fsS https://<msr-host>/api/v2.0/health | jq` — each component (`core`, `database`, `redis`, `registry`, `registryctl`, `jobservice`, `trivy`, `portal`) is `healthy`/`unhealthy`. `curl -sS https://<msr-host>/api/v2.0/systeminfo | jq` gives the version (public fields only).
   TLS errors here (`x509`) are a certificate problem: `echo | openssl s_client -connect <msr-host>:443 -servername <msr-host> 2>/dev/null | openssl x509 -noout -subject -issuer -dates`.
2. **Pods.** `kubectl -n <msr-ns> get pods -o wide`; for any not Running, `k0an-pod-failure`. Database or redis down takes the whole registry with it.
3. **Pull/push failures from clusters.** Read the exact error from the pod event (`ImagePullBackOff` message):
   - `x509: certificate signed by unknown authority` → the node's container runtime does not trust MSR's CA (k0s: containerd config on the hosts).
   - `401/unauthorized` → missing or wrong imagePullSecret in that namespace (check it exists and is referenced; never read it).
   - `403` → project permissions or a robot account without pull rights; or a Harbor "prevent vulnerable images" policy.
   - `404/manifest unknown` → wrong repository/tag (`oras repo tags <msr-host>/<project>/<repo>` with the person's own credentials).
   - `toomanyrequests` / quota exceeded → project quota.
4. **Storage.** The registry PVC or object storage: `kubectl -n <msr-ns> get pvc`, `kubectl -n <msr-ns> exec deploy/<registry> -- df -h /storage` only if the person allows exec. Garbage collection and retention runs are jobs in jobservice; failures show in the jobservice log.
5. **Replication / scanning.** jobservice log: `kubectl -n <msr-ns> logs deploy/<jobservice> --since=1h | grep -iE 'error|fail'`; trivy pod log for scanner DB download failures (often egress blocked).
6. **Certificates.** cert-manager `Certificate` for the MSR ingress (`kubectl -n <msr-ns> get certificates`), expiry as in `k0an-fleet-health`.

Never ask for or handle MSR admin passwords or robot tokens; API calls that need them are for the person to run.
