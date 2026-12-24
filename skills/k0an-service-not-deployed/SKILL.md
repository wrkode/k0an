---
name: k0an-service-not-deployed
description: An application/service that k0rdent installs on a cluster (ServiceTemplate via ClusterDeployment serviceSpec or MultiClusterService, delivered by Sveltos) is failing, stuck, or not deployed; or a Helm release on a managed cluster is not ready.
---

# Service not deployed

1. **What should be there.** `kubectl -n <ns> get clusterdeployment <cluster> -o jsonpath='{.spec.serviceSpec}'` and `kubectl get multiclusterservices -o wide` (which select the cluster by label: compare with `kubectl -n <ns> get clusterdeployment <cluster> --show-labels`).
2. **Its state.** `kubectl -n <ns> get clusterdeployment <cluster> -o jsonpath='{range .status.services[*]}{.name}{" "}{.template}{" "}{.state}{": "}{.failureMessage}{"\n"}{end}'` (multi-cluster services: `kubectl get multiclusterservice <mcs> -o yaml`, `.status`) and the matching Sveltos summary:
   `kubectl -n <ns> get clustersummaries -o yaml | yq '.items[] | select(.spec.clusterName=="<cluster>") | .status.featureSummaries'`
   `failureMessage` is usually the Helm error.
3. **The template.** `kubectl -n <ns> get servicetemplate <tmpl> -o jsonpath='{.status.valid}{" "}{.status.validationError}{" "}{.spec.helm}'`. An invalid template installs nowhere; a chart/version that does not exist in the source fails here.
4. **The chart source.** For the template's HelmRepository/OCIRepository: `flux get sources all -n <ns>`; unreachable or unauthorized registries show here.
5. **Inside the cluster.** If the release installed but its workloads do not run, check the service's namespace on the workload cluster and follow `k0an-pod-failure`.
6. **Dependencies.** A missing CRD (`no matches for kind`) means another service must come first; check it is attached and deployed.

Report the service, its state and the message that explains it. k0rdent reinstalls what it manages, so the fix goes to the ServiceTemplate, the service's `values`, or the ClusterDeployment/MultiClusterService — never to the objects inside the cluster (they come back). Say so when asked to change them directly.
