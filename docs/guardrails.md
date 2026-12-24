# Guardrails

These layers are listed from hardest to softest. Only RBAC is a true boundary; the other layers are guardrails
([Prism: agent identity](https://github.com/Mirantis/prism/blob/main/docs/agent-identity.md)).

1. **RBAC** on k0an's identity ([Install](install.md#cluster-access)).
2. **The k0an guard** (the `k0an-guard` extension, with the plugin hook as a fallback). It refuses any call that:
   - prints credentials;
   - impersonates another user;
   - deletes Namespaces, CRDs, cluster RBAC, Management, Releases or nodes, or anything in a protected namespace;
   - changes anything during a heartbeat, scheduled task, goal or webhook run;
   - applies a change the person has not approved.

   It also masks credentials in every tool result.
3. **The tool risk gate** (`TOOL_RISK_GATE_MODE=enforce`) applies the Agent Guide: dry run first, then approval,
   one change at a time. In a new environment, start with `observe` to see what it would block.
4. **Locked-in mode** stops the agent from rewriting its own Soul and memory. Use it for shared agents.

To allow more, edit the Agent Guide. To allow less, narrow the RBAC.

## Change tools

k0an only reads by default. To let it make changes that a person approves:

1. Bind `k0an-operator` in the namespaces it may change (chart: `clusterAccess.rbac.operatorNamespaces`).
2. Turn on the change tools (chart: `writes.enabled`, or `K0AN_WRITE_TOOLS=on`).

Every change then takes three steps, and no model can skip one:

| Step | What happens |
|---|---|
| `*_check` | Restart, scale, Flux reconcile/suspend, pod delete, cordon or ClusterDeployment upgrade. k0an reads the object, refuses protected namespaces, has the API server dry-run the change and returns a plan id. |
| Approval | k0an asks in a question card. The guard records the person's **Apply**, and only for that conversation. |
| `apply_change` | Allowed once, within 30 minutes, never in an unattended run. It applies only if the object is unchanged since the check, with field manager `k0an`. |
