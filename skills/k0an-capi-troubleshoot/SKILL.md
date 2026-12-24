---
name: k0an-capi-troubleshoot
description: Cluster API problems behind a k0rdent/MKE cluster — Cluster not provisioned, control plane not ready (K0sControlPlane, K0smotronControlPlane), Machines stuck Provisioning/Pending/Failed, MachineDeployment not scaling, MachineHealthCheck remediation loops, provider (AWS, Azure, GCP, vSphere, OpenStack, Docker, KubeVirt) errors.
---

# Cluster API

**Fastest path:** `capi_describe` (namespace, cluster name) gives the tree with every condition that is not OK.

Ownership chain: `Cluster` → `controlPlaneRef` (`K0sControlPlane`/`K0smotronControlPlane`) + `infrastructureRef` (`AWSCluster`, `AzureCluster`, …) → `MachineDeployment` → `MachineSet` → `Machine` → bootstrap (`K0sWorkerConfig`) + infrastructure machine (`AWSMachine`, …). Find the first object in the chain that is not ready; its condition message is the cause.

1. **Tree with conditions.** `clusterctl describe cluster <name> -n <ns> --show-conditions all --grouping=false`. Without clusterctl:
   `kubectl -n <ns> get cluster,kcp,k0smotroncontrolplanes,machinedeployments,machinesets,machines -o wide 2>/dev/null`
2. **Infrastructure first.** `kubectl -n <ns> get <infra-cluster-kind> -o yaml` — VPC/network/load balancer errors, quota, credential refusals (`AWSCluster` `.status.conditions`, `.status.failureMessage`).
3. **Control plane.** `kubectl -n <ns> get k0scontrolplane,k0smotroncontrolplane -o yaml` — `ready`, `initialized`, `replicas` vs `readyReplicas`, conditions. For k0smotron (hosted control plane) the control plane runs as pods in the management cluster: `kubectl -n <ns> get pods -l app=k0smotron` (or `kmc-<name>-*`) and their logs; etcd/kine PVCs must be Bound.
4. **Machines.** For each Machine not `Running`: `kubectl -n <ns> get machine <m> -o yaml` — `.status.phase`, `.status.failureReason/Message`, conditions `InfrastructureReady`, `BootstrapReady`, `NodeHealthy`. Then its infrastructure machine (`.spec.infrastructureRef`): instance state, provider error. `Provisioned` but no node → bootstrap/join failure (see `k0an-k0s-troubleshoot`); `NodeHealthy=False` → `k0an-node-not-ready`.
5. **MachineHealthChecks.** `kubectl -n <ns> get machinehealthchecks` — `expectedMachines` vs `currentHealthy`, `remediationsAllowed`. Machines replaced over and over mean the underlying fault persists.
6. **Provider controller logs.** `kubectl get deploy -A | grep -E 'cap[a-z]*-controller|k0smotron|cluster-api'` then `kubectl -n <ns> logs deploy/<controller> --since=30m | grep -i <name>`.
7. **Paused clusters.** `spec.paused: true` or the `cluster.x-k8s.io/paused` annotation stops reconciliation (common after a `clusterctl move` or k0rdent backup/restore).

Report the first failing object, its condition/failure message, and whether the fix is in the provider (quota, credential, image), the ClusterDeployment config, or the infrastructure itself.
