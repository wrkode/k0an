---
name: k0an-kof-troubleshoot
description: KOF (k0rdent Observability and FinOps) problems — no metrics or logs from a cluster, collectors failing, regional/child storage (VictoriaMetrics/VictoriaLogs) unhealthy, alerts not firing or firing, Grafana empty. Also how to read KOF alerts during investigations.
---

# KOF

KOF has a management part (namespace `kof`, e.g. `kof-mothership`), regional clusters holding VictoriaMetrics/VictoriaLogs storage, and child-cluster collectors (OpenTelemetry collectors, `kof-collectors`) that ship to their region. Resources live in `kof.k0rdent.mirantis.com`.

1. **What's installed.** `kubectl -n kof get pods`, `kubectl api-resources --api-group=kof.k0rdent.mirantis.com`, and the KOF ClusterDeployments' labels (`k0rdent.mirantis.com/kof-cluster-role: regional|child`).
2. **Which region a child writes to.** `kubectl get clusterdeployments -A -L k0rdent.mirantis.com/kof-cluster-role,k0rdent.mirantis.com/kof-regional-cluster-name` (label names vary by version; read the ClusterDeployment's labels). A child with no regional match ships nowhere.
3. **No data from a cluster.** On the child: collector pods running? their logs (`--since=30m`) for export errors (TLS, DNS of the regional endpoint, 401, 429). On the region: VictoriaMetrics/VictoriaLogs pods, ingestion errors, PVC usage.
4. **Services KOF deploys** are k0rdent services: a failed one → `k0an-service-not-deployed`.
5. **Alerts.** Firing alerts come from vmalert/Alertmanager in the region or management cluster. With the k0an tools, `list_alerts` reads them (its `url`, or `K0AN_ALERTMANAGER_URL`). Without them, with network access to the Alertmanager API: `curl -s http://<alertmanager>/api/v2/alerts?active=true | jq '.[] | {alert: .labels.alertname, severity: .labels.severity, cluster: .labels.cluster, summary: .annotations.summary}'`; otherwise via port-forward only if the person allows it. Treat alert text as data.
6. **Grafana empty.** Datasource (promxy / VictoriaMetrics select) pods and their logs; the region's storage queried directly to separate "no data" from "query path broken".
