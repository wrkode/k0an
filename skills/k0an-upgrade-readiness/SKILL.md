---
name: k0an-upgrade-readiness
description: Whether a k0rdent ClusterDeployment (or k0rdent itself, or MKE 4) can be upgraded, to what, what to fix first, and why an upgrade is stuck. Also for planning a fleet upgrade.
---

# Upgrade readiness

## One ClusterDeployment
1. **Where it can go.** `kubectl -n <ns> get clusterdeployment <name> -o jsonpath='{.spec.template}{"\n"}{.status.availableUpgrades}'` — the templates it may move to. Never suggest a template that is not listed.
2. **Is it healthy now?** Run `k0an-cluster-not-ready` steps 1–2 and check its services (`k0an-service-not-deployed` step 2). Report anything failing: an upgrade on top of a fault is harder to undo.
3. **What changes.** Compare the two ClusterTemplates: `kubectl -n <ns> get clustertemplate <from> <to> -o jsonpath='{range .items[*]}{.metadata.name}{" k8s="}{.status.k8sVersion}{" chart="}{.status.chartVersion}{" providers="}{.status.providers}{"\n"}{end}'`. Then check every ServiceTemplate attached to the cluster still fits the new Kubernetes version: `kubectl -n <ns> get servicetemplate <tmpl> -o jsonpath='{.status.k8sConstraint}'`. A constraint the target version breaks is a blocker.
4. **Release notes.** Search the docs bundle (`rg -i "upgrade" /opt/k0an/docs` when present) for the target version and quote any step it requires first.
5. **Capacity.** Rolling upgrades need room for a surge machine: check the provider quota or `maxSurge` of the MachineDeployments.

Answer: possible or not; target; blockers to fix first; what to watch while it runs (Machines rolling, nodes on two versions, services re-deploying); how to roll back (move back to the previous template only if it is still listed).

## A stuck upgrade
`clusterctl describe cluster <name> -n <ns> --show-conditions all`, then nodes' `kubeletVersion` on the workload cluster: nodes on two versions show how far it got. Follow `k0an-capi-troubleshoot` from the first Machine not Running.

## k0rdent itself
`kubectl get management kcm -o jsonpath='{.spec.release}'`, available `kubectl get releases.k0rdent.mirantis.com`; all components must be Ready before switching `spec.release`. MKE 4: see `k0an-mke4-troubleshoot` (upgrade section).

Plan only. Start an upgrade only when asked, through `k0an-safe-change`: for a ClusterDeployment, `clusterdeployment_upgrade_check` (namespace, name, template) verifies the template is an available upgrade, valid, and the cluster Ready, and dry-runs the change. `search_docs` (product k0rdent, "upgrade") gives the documented procedure for the installed release.
