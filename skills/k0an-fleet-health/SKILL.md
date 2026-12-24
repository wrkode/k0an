---
name: k0an-fleet-health
description: Read-only health sweep of a k0rdent management cluster and everything it manages (k0rdent, ClusterDeployments, Sveltos, CAPI, Flux, certificates, backups, KOF, MKE 4). Use for heartbeat checks, "is everything OK?", daily health reports and before any upgrade.
---

# Fleet health sweep

**Fastest path:** call `list_problems` (k0an tools) once per management context — it runs blocks 1–9 below in one call, including stale Velero schedules, SveltosClusters Sveltos cannot reach and, when `K0AN_ALERTMANAGER_URL` is set, critical alerts. `list_alerts` lists every firing alert. Use the commands below to dig into a block or when the k0an tools are not available.

Read only. Run each block against every management context (`kubectl config get-contexts -o name`), with `--context <ctx>` on every command. Skip a block whose CRDs are absent (`kubectl api-resources --api-group=<group>` is empty) and say it is not installed. Collect findings as rows: **severity** (critical / warning / info), **cluster**, **object**, **what is wrong** (the exact message), **since** (the condition's `lastTransitionTime`).

1. **k0rdent management**
   ```sh
   kubectl get management -o jsonpath='{range .items[*]}{.metadata.name}{"\t"}{range .status.conditions[*]}{.type}={.status} {end}{"\n"}{end}'
   kubectl get management kcm -o jsonpath='{range .status.components.*}{@}{"\n"}{end}'
   kubectl get releases.k0rdent.mirantis.com
   kubectl -n kcm-system get pods --field-selector=status.phase!=Running,status.phase!=Succeeded
   ```
   A component with `success: false` names its error. Not-ready Management is **critical**.

2. **ClusterDeployments**
   ```sh
   kubectl get clusterdeployments -A -o jsonpath='{range .items[*]}{.metadata.namespace}/{.metadata.name}{"\t"}{.spec.template}{"\t"}{range .status.conditions[?(@.status!="True")]}{.type}: {.message}; {end}{"\n"}{end}'
   ```
   Any false condition is a finding. Older than 30 minutes while provisioning or upgrading: **critical**. For details use `k0an-cluster-not-ready`.

3. **Services (Sveltos)**
   ```sh
   kubectl get clustersummaries -A -o jsonpath='{range .items[*]}{.metadata.namespace}/{.metadata.name}{"\t"}{range .status.featureSummaries[?(@.status!="Provisioned")]}{.featureID}={.status}: {.failureMessage}; {end}{"\n"}{end}'
   ```
   `Failed` / `FailedNonRetriable` are **warning** (critical on production clusters). Details: `k0an-service-not-deployed`.

4. **Cluster API**
   ```sh
   kubectl get machines -A -o wide | awk 'NR==1 || $0 !~ /Running/'
   kubectl get machinedeployments -A
   ```
   Machines stuck in `Provisioning`/`Failed`, or MachineDeployments with READY < REPLICAS: **warning**.

5. **Flux** (k0rdent's own components)
   ```sh
   flux get helmreleases -A --status-selector ready=false
   flux get sources all -A --status-selector ready=false
   ```

6. **Certificates**
   ```sh
   kubectl get certificates -A -o jsonpath='{range .items[*]}{.metadata.namespace}/{.metadata.name}{"\t"}{.status.notAfter}{"\t"}{.status.conditions[?(@.type=="Ready")].status}{"\n"}{end}'
   ```
   Not Ready, or `notAfter` within 21 days: **warning**; within 7 days: **critical**.

7. **Backups**
   ```sh
   kubectl get managementbackups.k0rdent.mirantis.com -A 2>/dev/null
   kubectl get backups.velero.io -A --sort-by=.status.startTimestamp 2>/dev/null | tail -5
   ```
   Latest backup `Failed`/`PartiallyFailed`, or older than its schedule: **warning**.

8. **KOF** (namespace `kof`): `kubectl -n kof get pods` not Running; firing critical alerts with `list_alerts` (matchers `["severity=critical"]`), or the Alertmanager API if the k0an tools are not available (see `k0an-kof-troubleshoot`).

9. **MKE 4** (namespace `mke`): `kubectl -n mke get mkeconfig mke -o yaml` status, `kubectl get mkereleases`, and node `kubeletVersion`s that disagree. See `k0an-mke4-troubleshoot`.

## Reporting

- Compare with your memory of the last sweep (`memory_search` "fleet health"). Report only rows that are new, worse, or resolved. If none, report nothing (in a heartbeat) or "all healthy" with the counts (when asked).
- Order critical → warning → info. One table, then one line per critical row with the next step.
- Save a short summary of this sweep with `memory_write` (category observation) so the next sweep can compare.
