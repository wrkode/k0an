---
name: k0an-sveltos-troubleshoot
description: Sveltos (projectsveltos) problems — ClusterProfile/Profile not applied to a cluster, ClusterSummary features Failed, configuration drift, cluster not registered (SveltosCluster), ClusterHealthCheck or EventTrigger not firing. k0rdent delivers every service through Sveltos.
---

# Sveltos

**Fastest path:** `sveltos_status` lists every failing feature with its message; `clusterdeployment_status` shows them per cluster.

Sveltos runs on the management cluster in `projectsveltos` (addon-controller, classifier, sc-manager, event-manager, healthcheck-manager, shard controllers) and puts `sveltos-agent`/`drift-detection-manager` on managed clusters. k0rdent turns `ClusterDeployment.spec.serviceSpec` and `MultiClusterService` into Sveltos profiles; fix services at the k0rdent level (`k0an-service-not-deployed`), not by editing the generated profiles.

1. **Is the cluster known to Sveltos?**
   `kubectl get sveltosclusters -A` (k0rdent-adopted/registered clusters) or the CAPI `Cluster` for CAPI clusters. `.status.connectionStatus` / `.status.failureMessage` show a kubeconfig or connectivity problem.
2. **Is a profile selecting it?** `kubectl get clusterprofiles,profiles -A` and each one's `spec.clusterSelector` against the cluster's labels (`kubectl -n <ns> get cluster <name> --show-labels`, or the SveltosCluster's). Also `sveltosctl show addons --cluster=<name> --namespace=<ns>`.
3. **What failed.**
   `kubectl -n <ns> get clustersummaries -o yaml | yq '.items[] | select(.spec.clusterName=="<name>") | {"name": .metadata.name, "features": .status.featureSummaries}'`
   Per feature (`Resources`, `Helm`, `Kustomize`): `status` (`Provisioned`, `Provisioning`, `Failed`, `FailedNonRetriable`, `Removing`, `Removed`), `failureMessage`, `failureReason`, `consecutiveFailures`. The failureMessage is usually the Helm or apply error verbatim.
   Also `.status.helmReleaseSummaries` for conflicts ("managed by another profile").
4. **Conflicts.** Two profiles deploying the same Helm release or resource: the loser reports a conflict. `stopOnConflict` / `priority` in the k0rdent serviceSpec decide who wins.
5. **Drift.** `syncMode: ContinuousWithDriftDetection` re-applies changed objects; `driftHistory` in featureSummaries shows what drifted. Repeated drift means someone or something keeps changing the object (find it in the cluster's audit or events), or a `driftExclusions`/`driftIgnore` is missing for a field another controller owns.
6. **Controllers.** `kubectl -n projectsveltos get pods`; `kubectl -n projectsveltos logs deploy/addon-controller --since=30m | grep -i <cluster>`. On the managed cluster: `kubectl -n projectsveltos get pods` for sveltos-agent and drift-detection-manager.
7. **Health checks and events.** `kubectl get clusterhealthchecks,healthchecks,eventtriggers,eventsources -A`; status shows matching clusters and last notification.

Report the profile, the cluster, the feature, its status and the exact failureMessage, and where the fix belongs (k0rdent service values/template, the profile's selector, or the cluster labels).
