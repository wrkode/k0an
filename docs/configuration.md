# Configuration

k0an reads every [Prism variable](https://github.com/Mirantis/prism/blob/main/docs/configuration.md), plus these:

| Variable | Purpose |
|---|---|
| `K0AN_KUBECONFIG` | A whole kubeconfig, raw or base64 |
| `K0AN_KUBE_SERVER`, `K0AN_KUBE_TOKEN`, `K0AN_KUBE_CA_DATA`, `K0AN_KUBE_CONTEXT` | One cluster, accessed with a bearer token |
| `K0AN_CONSOLE_URL`, `K0AN_CONSOLE_TOKEN` | The k0rdent console's MCP tools |
| `K0AN_WRITE_TOOLS=on` | The change tools ([Guardrails](guardrails.md#change-tools)) |
| `K0AN_MSR_URL`, `K0AN_MSR_AUTH`, `K0AN_MSR_CA_FILE` | Mirantis Secure Registry (see below) |
| `K0AN_ALERT_WEBHOOK_SECRET`, `K0AN_ALERT_WEBHOOK_DELIVER` | The alert webhook ([Alerts](alerts.md)) |
| `K0AN_ALERTMANAGER_URL`, `K0AN_ALERTMANAGER_TOKEN` | Alertmanager polling and `list_alerts` |
| `K0AN_DOCS_DIR` | Docs bundle directory (`/opt/k0an/docs`) |
| `K0AN_SYNC=off` | Don't sync k0an's bundle at start |
| `K0AN_MCP_LOG` | Log level of the tool server (`warn`) |

The image sets `AGENT_NAME=k0an`. The chart sets `TOOL_RISK_GATE_MODE=enforce`.

## Mirantis Secure Registry

With only `K0AN_MSR_URL` set, `msr_health` checks MSR's components without credentials. For storage, quotas,
replication, garbage collection and job queues (`msr_status`), create a read-only robot account and set
`K0AN_MSR_AUTH` to `Basic <base64 of name:secret>`. If MSR uses a private CA, set `K0AN_MSR_CA_FILE` to the CA
file.

## Product docs

`search_docs` searches documentation that is built into the image. It works offline and uses no model. The docs
cover k0rdent, k0s, k0smotron, Cluster API, Sveltos, MKE 4 and MSR 4, each pinned to a commit in
[docs-sources.yaml](../docs-sources.yaml). To build an image without them, run `make image K0AN_DOCS=off`.

## Upgrades

A new image replaces k0an's own skills, plugin, extensions and docs at start. Skills and plugins you wrote are kept,
even if their names match k0an's. The seed documents (Soul, Agent Guide, Heartbeat) apply only on the first start;
after that, edit them on the Profile page.
