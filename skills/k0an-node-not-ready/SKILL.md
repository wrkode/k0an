---
name: k0an-node-not-ready
description: A node is NotReady, under memory/disk/PID pressure, or pods are being evicted from it, on a management or managed cluster (k0s, MKE 4 or any CAPI cluster).
---

# Node not ready

1. `kubectl get nodes -o wide` and `kubectl get node <node> -o jsonpath='{range .status.conditions[*]}{.type}={.status} {.reason}: {.message} ({.lastHeartbeatTime}){"\n"}{end}'`; also taints (`.spec.taints`) and allocatable vs capacity.
2. Decide by condition:
   - **Ready=Unknown, "Kubelet stopped posting node status"**: the machine or kubelet is down or cut off. Check the CAPI Machine for it (`kubectl get machines -A -o wide | grep <node>`) — `Failed`/`Deleting` or a MachineHealthCheck remediation explains it. On k0s: the `k0sworker` service on the host (`k0an-k0s-troubleshoot`).
   - **MemoryPressure / DiskPressure / PIDPressure**: out of room; `kubectl top pods -A --sort-by=memory | head` and evictions in `kubectl get events -A --field-selector reason=Evicted`.
   - **NetworkUnavailable** or **NetworkPluginNotReady**: the CNI pods on that node (`kubectl -n kube-system get pods -o wide --field-selector spec.nodeName=<node>`; k0s ships kube-router or Calico).
3. `kubectl get events -A --field-selector involvedObject.kind=Node,involvedObject.name=<node>`.

Report affected nodes, condition, message and since when. Say plainly when the cause is on the host itself and outside what you can read. Draining or cordoning is a change (`k0an-safe-change`), always with approval.
