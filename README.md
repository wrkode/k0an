# k0an

An operations agent for Mirantis platforms that keeps working after the conversation ends.

k0an knows k0rdent (KCM, KOF), MKE 4, k0s, k0smotron, Cluster API, Sveltos, Flux, Kubernetes and Mirantis Secure
Registry. It finds out why things break, helps fix them with approval, and keeps watch through heartbeat checks,
alert investigations and scheduled reports.

k0an is a distribution of [Prism](https://github.com/Mirantis/prism). It pins a Prism release and adds its
identity, runbooks, tools and guardrails through Prism's extension points, without modifying Prism.

## What it adds

- **Tools:** `k0an-mcp`, an MCP server written in Rust. It reads the fleet in one sweep (`list_problems`), digs
  into ClusterDeployments, CAPI, Sveltos, Flux, certificates, alerts and MSR, and searches product docs offline.
- **Runbooks:** 16 skills, one per product and failure class ([skills/](skills)).
- **Guardrails:** read-only RBAC by default; secrets are never printed; a change requires a dry run and the
  person's approval; no changes at all in unattended runs.
- **Fleet page:** what is wrong on every cluster, what is new, what cleared, with a Check now button.
- **Alerts:** Alertmanager webhooks or polling, each alert investigated read-only.

## Install

```bash
kubectl create namespace k0an
kubectl -n k0an create secret generic k0an-env \
  --from-literal=LLM_PROVIDER=anthropic --from-literal=ANTHROPIC_API_KEY=<key>
helm install k0an oci://ghcr.io/wrkode/charts/k0an -n k0an --set existingSecret=k0an-env
```

Images are signed with cosign and come with an SBOM and provenance:

```bash
cosign verify ghcr.io/wrkode/k0an-agent:<tag> \
  --certificate-identity-regexp '^https://github.com/wrkode/k0an/' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

## Docs

| | |
|---|---|
| [Install](docs/install.md) | Where k0an runs, cluster access, RBAC |
| [Using k0an](docs/using.md) | The Web UI, Fleet, approvals, alerts, chat channels |
| [Guardrails](docs/guardrails.md) | What k0an may do, approvals and change tools |
| [Alerts and Fleet](docs/alerts.md) | Alert webhooks, polling, the Fleet page |
| [Configuration](docs/configuration.md) | Environment variables, MSR, docs search, upgrades |
| [Development](docs/development.md) | Build, lab, tests, releases |

## License

[Apache-2.0](LICENSE).
