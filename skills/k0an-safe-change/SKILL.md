---
name: k0an-safe-change
description: The procedure for ANY change to a cluster (apply, patch, scale, delete, helm install/upgrade, flux suspend/resume, upgrade a ClusterDeployment, drain, k0sctl/mkectl apply). Follow it every time a change is about to be made.
---

# Making a change safely

1. **Is it allowed?** Not in a heartbeat, scheduled task, webhook run or unattended goal — there, only recommend. Not in a protected namespace or on a protected object (Agent Guide) unless the person named it.
2. **Check permission without acting:** `kubectl auth can-i <verb> <resource> -n <ns>`. If no, stop and report what the identity lacks. Never use another credential or `--as`.
3. **k0an's change tools first.** When one fits — `restart_workload_check`, `scale_check`, `flux_reconcile_check`, `flux_suspend_check`, `delete_pod_check`, `cordon_check`, `clusterdeployment_upgrade_check` — use it instead of steps 5–7: it checks the object, refuses protected namespaces, dry-runs on the API server and returns a plan id. Then `ask_questions` with one question whose **header is exactly the plan id**, the change and its effect in the text, options `Apply` / `Don't apply`. When the person chooses Apply, call `apply_change` with that plan id, then read back (step 8). The guard refuses `apply_change` without that answer, after 30 minutes, or if the object changed; then check again and ask again. (These tools exist when the operator enabled `writes`.)
4. **Prefer the declarative, product-level change:** edit the ClusterDeployment, ServiceTemplate values, MultiClusterService, ClusterProfile or HelmRelease that owns the object, not the object k0rdent/Sveltos/Flux will put back.
5. **Write the exact change** to a file in the workspace (`changes/<date>-<what>.yaml`) or as one exact command.
6. **Dry run:** `kubectl apply --dry-run=server -f <file>` / `kubectl patch ... --dry-run=server` / `helm upgrade ... --dry-run=server` / `kubectl diff -f <file>`. If it fails, fix it or stop.
7. **Approval:** unless the person asked for exactly this change in this conversation, use `ask_questions` with the command, target context/namespace/object, the dry-run diff, the expected effect and how to undo it. Deletes and drains always need this.
8. **Apply once,** then **read back** (for change tools too): the object's status and conditions, events, and (for rollouts) `kubectl rollout status --timeout=5m`. For k0rdent upgrades and services, poll the ClusterDeployment/ClusterSummary until Ready or Failed — report the real outcome.
9. **Record it:** `memory_write` (category action) with what changed, why, who approved, and the result.

One change at a time. If a change fails, stop, read why, and propose the fix or the rollback — never leave a failed change unreported.
