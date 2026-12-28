# Changelog

All notable changes. Releases follow [semver](https://semver.org); each section becomes the release notes.

## Unreleased

## v0.1.2 - 2026-12-28

- k0an's HTTP client for Alertmanager and MSR also trusts the system CA bundle, so it works behind a
  platform proxy with a private CA.
- Docs: [Using k0an](docs/using.md), polling KOF's Alertmanager through a Mirantis Agent Platform relay, and the
  model's minimum context window.
- Crate versions follow the release, so the tools report it.

## v0.1.1 - 2026-12-26

- `platform/sandbox.yaml`: k0an as a Mirantis Agent Platform sandbox (`nexusctl sandbox create -f`), reaching
  clusters through the platform's Kubernetes integrations and relays.
- A kubeconfig context named `<namespace>/<name>` is used for that workload cluster instead of its kubeconfig
  Secret, and `list_contexts` lists those clusters.
- When the kubeconfig has no current context, or a workload cluster as current, k0an defaults to the management
  cluster.
- k0an's Kubernetes client honours `HTTPS_PROXY`, as the platform's sandbox requires.

## v0.1.0 - 2026-12-25

First release, on Prism `v2026.12.23093020` (extension interface 1.4.0).

- **Agent:** seeded identity and 16 runbooks for k0rdent, KOF, MKE 4, k0s, k0smotron, Cluster API, Sveltos, Flux
  and MSR 4.
- **Tools:** `list_problems` sweeps a management cluster in one call; read tools for any kind except Secrets,
  events, logs, CAPI, Sveltos, certificates, alerts and MSR; offline product docs search.
- **Changes:** opt-in `*_check` tools dry-run a change, and `apply_change` applies it once after the person approves.
- **Guardrails:** `k0an-guard` extension and plugin hook: no credential output, masked results, protected
  namespaces, no changes in unattended runs. Read-only RBAC by default.
- **Autonomy:** heartbeat checks, the Fleet page, alert webhooks and Alertmanager polling.
- **Packaging:** multi-arch image and Helm chart, signed with cosign, with SBOM and provenance.
