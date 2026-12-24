---
name: k0an-mke4-troubleshoot
description: Mirantis Kubernetes Engine 4 (MKE 4) problems — MkeConfig not applied or degraded, components unhealthy, upgrade stuck, backups failing, MKE child clusters not ready, mkectl apply/upgrade errors.
---

# MKE 4

MKE 4 is built on k0s (and, for child clusters, k0rdent). Its desired state is the `MkeConfig` named `mke` in namespace `mke` (`mke.mirantis.com/v1alpha1`), reconciled by the MKE operator; `mkectl` applies it from an `mke4.yaml` file. Related kinds: `MkeRelease` (installed/available versions), `MkeBackup`, `MkeChildConfig` (child clusters).

1. **Is MKE healthy?**
   `kubectl -n mke get mkeconfig mke -o yaml` — read `.status` (conditions, component states, version) — and `kubectl get mkereleases -o wide`.
   `kubectl -n mke get pods` and `kubectl -n mke get events --sort-by=.lastTimestamp | tail -20`. The operator's log explains a config it cannot apply: `kubectl -n mke logs deploy/<operator deployment> --since=30m` (find it with `kubectl -n mke get deploy`).
2. **Components.** Components are Helm charts installed through k0s: `kubectl get charts.helm.k0sproject.io -A` and Flux/Helm releases in `mke`/`kube-system`; follow `k0an-pod-failure` for any not running (ingress, CNI, auth/dex, monitoring).
3. **Versions agree?** `kubectl get nodes -o custom-columns=NAME:.metadata.name,KUBELET:.status.nodeInfo.kubeletVersion` and `kubectl get controlnodes.autopilot.k0sproject.io`. Mixed versions = an upgrade in progress or stopped (see 5).
4. **Child clusters.** `kubectl get mkechildconfigs -A` — `.status.conditions` (Ready and its message), `.status.externalAddress`, `.status.licenseStatus`. Child clusters are k0rdent ClusterDeployments: continue with `k0an-cluster-not-ready`.
5. **Upgrade.** `mkectl upgrade` drives a k0s autopilot plan plus component upgrades. Stuck: autopilot `plans` state (`k0an-k0s-troubleshoot`), the operator's log, and the latest `MkeBackup` taken before it (`kubectl -n mke get mkebackups --sort-by=.metadata.creationTimestamp`). Do not retry an upgrade before the cause is known.
6. **Backups.** `kubectl -n mke get mkebackups -o wide` — last status and error; backup storage (S3/in-cluster) reachable; Velero-related pods healthy if used.
7. **mkectl errors.** mkectl runs from an admin workstation with the cluster's `mke4.yaml` and SSH access; ask the person for the full output of the failing command with `--verbose`/`--debug` (check `mkectl --help`; flags differ by version) — never for credentials.

Report the component, its state and message, the versions involved, and whether the fix is in `mke4.yaml` (then `mkectl apply`, a change: `k0an-safe-change`) or in the infrastructure.
