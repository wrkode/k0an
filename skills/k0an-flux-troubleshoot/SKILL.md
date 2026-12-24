---
name: k0an-flux-troubleshoot
description: Flux problems on a k0rdent management cluster — HelmRelease failed/stalled (install, upgrade, test, rollback errors), HelmRepository/OCIRepository/GitRepository not ready (auth, TLS, unreachable), KCM component or provider not installed because its Flux release failed.
---

# Flux

k0rdent installs its own components (KCM, CAPI providers, Sveltos, cert-manager, Velero) and templates' charts with Flux in `kcm-system`.

1. `flux get helmreleases -A --status-selector ready=false` and `flux get sources all -A --status-selector ready=false`. (Without flux: `kubectl get helmreleases,helmrepositories,ocirepositories -A`.)
2. For a failing HelmRelease: `kubectl -n <ns> get helmrelease <hr> -o yaml` → `.status.conditions` (`Ready`, `Released`, `Remediated`, `Stalled`) messages and `.status.history`. `flux logs --kind=HelmRelease --name=<hr> -n <ns> --since=1h`.
   - `install retries exhausted` / `upgrade retries exhausted`: read the Helm error in the condition message; the chart's own pods may be failing (`k0an-pod-failure` in the release's target namespace).
   - `dependency ... is not ready`: fix the dependency first.
   - `values don't meet the specifications of the schema`: the values (from the k0rdent template/config) are invalid — quote the field.
3. For a failing source: TLS (`x509`), auth (`401/403`), DNS/egress, or a chart/version missing in the repository (`no chart version found`).
4. `Stalled` releases do not retry on their own. Recovering them (`flux reconcile helmrelease <hr> --force`, or suspend/resume) is a change — `k0an-safe-change`; in `kcm-system` it also needs the person to name the release (protected namespace).
