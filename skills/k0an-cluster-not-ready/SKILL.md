---
name: k0an-cluster-not-ready
description: A k0rdent ClusterDeployment (managed cluster) is not ready, stuck provisioning or upgrading, or failed. Use before answering why a cluster is not working.
---

# ClusterDeployment not ready

**Fastest path:** `clusterdeployment_status` (namespace, name) returns steps 1, 3, 4 and 6 in one call; `get_events` and `capi_describe` cover 2 and 4; `get_resource`/`get_pod_logs` with `cluster: <ns>/<name>` read inside the workload cluster (step 5).

Work from the management cluster outwards; stop at the first step that explains it. `<ns>`/`<name>` is the ClusterDeployment.

1. **Its conditions.**
   `kubectl -n <ns> get clusterdeployment <name> -o yaml` — read `.status.conditions` (every one not `True`, with `message`) and `.spec.template`, `.spec.credential`. A false condition usually names the stuck part: template, credential, infrastructure (CAPI), or services.
2. **Its events.** `kubectl -n <ns> get events --field-selector involvedObject.name=<name> --sort-by=.lastTimestamp | tail -20`. Provider errors (quota, image, refused credential) show here.
3. **Template and credential.**
   `kubectl -n <ns> get clustertemplate <template> -o jsonpath='{.status.valid}{" "}{.status.validationError}'`
   `kubectl -n <ns> get credential <credential> -o jsonpath='{.status.ready}{" "}{.status.conditions}'`
   An invalid template or a not-ready credential is the cause; say which and quote the error.
4. **Cluster API.** `clusterctl describe cluster <name> -n <ns> --show-conditions all` (falls back to `kubectl -n <ns> get cluster,machines,machinedeployments`). Follow `k0an-capi-troubleshoot` from the first object that is not ready.
5. **Inside the cluster** (needs access to `<name>-kubeconfig`, which only k0an's tools may read; do not print it). Nodes not Ready or system pods not starting are the cause: `k0an-node-not-ready`, `k0an-pod-failure`.
6. **Services.** If only services are not ready: `k0an-service-not-deployed`.
7. **Provider controllers.** Still unexplained: logs of the infrastructure provider in its namespace, e.g. `kubectl -n kcm-system logs deploy/capa-controller-manager --since=30m | grep -i <name>` (names vary by provider: `kubectl -n kcm-system get deploy`).

Report which step found the cause, the quoted message, and the fix. Never propose deleting the cluster unless asked.
