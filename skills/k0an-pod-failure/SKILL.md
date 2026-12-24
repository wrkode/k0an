---
name: k0an-pod-failure
description: A pod or workload (on the management cluster or a managed cluster) is crashing, restarting, pending, OOMKilled, failing to pull its image, or not ready. Finds the one cause.
---

# Pod failure

**Fastest path:** `list_resources` (kind pods, `unhealthy_only`), `get_events`, then `get_pod_logs` (with `previous: true` for a crash). Add `cluster: <ns>/<name>` for a workload cluster.

1. `kubectl -n <ns> get pods -o wide` — phase, restarts, node; `kubectl -n <ns> get pod <pod> -o jsonpath='{range .status.containerStatuses[*]}{.name}{" waiting="}{.state.waiting.reason}{" lastTerminated="}{.lastState.terminated.reason}{"/"}{.lastState.terminated.exitCode}{"\n"}{end}'`.
2. Decide by what you see:
   - **Pending**: `kubectl -n <ns> describe pod <pod>` events — insufficient cpu/memory, taints/affinity, an unbound PVC (`kubectl -n <ns> get pvc`).
   - **ImagePullBackOff / ErrImagePull**: quote the image and message — wrong name/tag, missing pull secret, registry unreachable or (for MSR) auth/quota; see `k0an-msr-troubleshoot` for an MSR registry.
   - **CrashLoopBackOff / restarts**: `kubectl -n <ns> logs <pod> -c <container> --tail=100`, and `--previous` for the last crash. The last lines before exit are the cause.
   - **OOMKilled** (exit 137): report the memory limit; `kubectl top pod -n <ns>` if metrics-server is present.
   - **Running, not Ready**: read the readiness probe in the spec and the log lines about the endpoint it calls.
   - **CreateContainerConfigError**: a referenced ConfigMap/Secret/key is missing (name it; do not read the Secret).
3. Many pods failing on one node → `k0an-node-not-ready`.
4. If the pod belongs to something k0rdent installs (a service), the fix goes to the service's values: `k0an-service-not-deployed`.

Report the single cause with the line that shows it, and which field of which manifest fixes it. Do not propose a change without evidence.
