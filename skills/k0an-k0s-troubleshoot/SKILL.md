---
name: k0an-k0s-troubleshoot
description: k0s and k0smotron cluster problems — controller or worker not joining, k0s control plane unhealthy (etcd/kine, konnectivity), autopilot upgrade Plans stuck, k0sctl apply/upgrade failures on standalone clusters, CNI (kube-router/calico) issues on k0s.
---

# k0s / k0smotron

k0s runs the control plane as host processes (not pods) on controllers — you will not see kube-apiserver/etcd pods. Workers run `k0sworker`. konnectivity tunnels API → kubelet traffic.

## From the Kubernetes API (what you can usually reach)
1. `kubectl get nodes -o wide` — workers only (controllers appear only with `--enable-worker`). `kubectl get controlnodes.autopilot.k0sproject.io` lists controllers with their k0s version.
2. System pods: `kubectl -n kube-system get pods -o wide` — `konnectivity-agent` (logs/exec/port-forward fail without it), `kube-proxy`, `coredns`, `kube-router` or `calico-*`, `metrics-server`. A konnectivity-agent not running on a node makes `kubectl logs` fail for pods there.
3. Upgrades: `kubectl get plans.autopilot.k0sproject.io -o yaml` — `.status.state` and per-command `.status.commands[].state` (`SchedulableWait`, `Schedulable`, `Completed`, `InconsistentTargets`, `IncompleteTargets`, `Restricted`, `MissingPlatform`, `MissingSignalNode`). `InconsistentTargets` means nodes are on mixed versions in a way autopilot refuses.
4. Helm extensions k0s installs: `kubectl get charts.helm.k0sproject.io -A` and their status.

## k0smotron (hosted control planes on the management cluster)
- `kubectl -n <ns> get clusters.k0smotron.io,k0smotroncontrolplanes -o wide`; control plane pods `kmc-<name>-<n>`: `kubectl -n <ns> logs kmc-<name>-0 --since=30m`.
- etcd/kine storage: `kubectl -n <ns> get pvc` bound; the control plane Service (LoadBalancer/NodePort) has an address workers can reach — workers failing to join usually means that address is unreachable.

## Standalone clusters (k0sctl)
- k0sctl needs the cluster's `k0sctl.yaml` and SSH access to hosts; you have neither by default. Ask the person to run `k0sctl apply --config k0sctl.yaml --dry-run` (or `--debug`) and share the output, or give you access.
- On a host (if a person runs it): `k0s status`, `k0s sysinfo`, `journalctl -u k0scontroller` / `k0sworker --since "30 min ago"`, `k0s etcd member-list` (controllers).

## Common causes
- Join tokens expired (`k0s token create --role=worker`), clock skew (certificate "not yet valid"), ports 6443/8132/9443 blocked between nodes, mixed versions across controllers, disk full on `/var/lib/k0s`.

Never print `k0s kubeconfig admin` output or anything from `/var/lib/k0s/pki`.
