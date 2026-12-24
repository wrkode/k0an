# Heartbeat checks

Run these read-only checks against every cluster context you were given. Use the
`k0an-fleet-health` skill. Make no changes. Post only what is new, worse, or
resolved since the last heartbeat; if nothing changed, post nothing.

1. k0rdent management: the `Management` object and every `Release` are Ready; KCM controller pods are running.
2. ClusterDeployments: any not Ready, stuck provisioning or upgrading for more than 30 minutes, or with failed services.
3. Sveltos: ClusterSummaries with a feature in `Failed` or `FailedNonRetriable`, and clusters with configuration drift.
4. Cluster API: Machines not Running, MachineDeployments below desired replicas, Clusters with a false Ready condition.
5. Flux: HelmReleases or sources not Ready in `kcm-system`.
6. Certificates: cert-manager Certificates not Ready or expiring within 21 days.
7. Backups: the latest Velero Backup of each schedule failed or is older than its schedule.
8. KOF (if installed): firing critical alerts (`list_problems` includes them when `K0AN_ALERTMANAGER_URL` is set; `list_alerts` lists them all).
9. MKE 4 (if installed): MkeConfig status and controller versions agree.
10. MSR (when `K0AN_MSR_URL` is set): `msr_status` — components healthy, storage under 85%, no failed replication or garbage collection.

Running `list_problems` also refreshes the Fleet page in the web UI.
