# Install

k0an is the Prism runtime plus k0an's bundle, so [Prism's docs](https://github.com/Mirantis/prism/tree/main/docs)
apply too. This page covers what is specific to k0an.

## Where it runs

| Where | How | Cluster access |
|---|---|---|
| Management cluster | `helm install k0an oci://ghcr.io/wrkode/charts/k0an -n k0an --set existingSecret=k0an-env` | Its own ServiceAccount (default) |
| Another cluster | Same chart, plus `--set clusterAccess.mode=kubeconfig --set clusterAccess.kubeconfigSecret=<secret>` | A kubeconfig Secret (key `config`) |
| Mirantis Agent Platform | A sandbox from [platform/sandbox.yaml](../platform/sandbox.yaml) ([below](#mirantis-agent-platform)) | A bearer token the platform injects |
| Docker | `make image run` ([Development](development.md)) | `K0AN_KUBECONFIG`, or `K0AN_KUBE_SERVER` + `K0AN_KUBE_TOKEN` |

The Web UI (port 3003) has no sign-in of its own. The chart's NetworkPolicy admits nothing; put an authenticating
proxy in front before you expose it.

## Cluster access

k0an always acts as its own identity, never as a person's. RBAC on that identity is the hard boundary, and the
audit log shows its actions as `system:serviceaccount:k0an:k0an`.

| Role | Grants | Bound |
|---|---|---|
| `k0an-reader` | Read access to Kubernetes and every product API group, except Secrets | Cluster-wide (default) |
| `k0an-child-access` | `get` Secrets, to read `<cluster>-kubeconfig` for workload clusters | Per namespace, opt-in |
| `k0an-operator` | The changes k0an may make after approval | Per namespace, opt-in |

The chart creates these roles. For a remote management cluster, apply them yourself:

```bash
kubectl apply -f deploy/rbac/k0an-reader-roles.yaml -f deploy/rbac/k0an-identity.yaml
kubectl -n team-a create rolebinding k0an-child-access --clusterrole=k0an-child-access --serviceaccount=k0an:k0an
```

Then create a long-lived token. Use a bearer token: the Agent Platform only injects credentials as request
headers, so client-certificate kubeconfigs don't work there.

```bash
kubectl -n k0an apply -f - <<'EOF'
apiVersion: v1
kind: Secret
metadata:
  name: k0an-token
  annotations: {kubernetes.io/service-account.name: k0an}
type: kubernetes.io/service-account-token
EOF
kubectl -n k0an get secret k0an-token -o jsonpath='{.data.token}' | base64 -d
```

Give k0an the result as `K0AN_KUBE_TOKEN`, together with `K0AN_KUBE_SERVER` and `K0AN_KUBE_CA_DATA`. For several
clusters, set `K0AN_KUBECONFIG` (base64) to a kubeconfig with one context per cluster.

## Mirantis Agent Platform

k0an runs as a sandbox. Install `nexusctl` from your platform (`curl -fsSL https://<platform>/install.sh | sh`),
then sign in with `nexusctl auth login`.

The sandbox reaches clusters through the platform, not directly: each cluster is registered with the project and
runs the platform's relay, which keeps a tunnel open to the platform. The platform writes one kubeconfig context per
cluster into the sandbox and checks every request; no cluster credential reaches the sandbox.

1. **Register the clusters.** For the management cluster and each workload cluster k0an should look inside:

   ```bash
   nexusctl integration kubernetes create --project <project> --name mgmt --display-name mgmt --relay-url tunnel://
   ```

   Use a display name without a slash for the management cluster, and `<namespace>/<name>` of the ClusterDeployment
   for workload clusters. The command prints the tunnel token once: store it in a Secret, not in a file.
2. **Run the relay** on each cluster: chart `nexus-kube-relay` from `oci://ghcr.io/lensapp/charts`, in tunnel mode,
   with the token, the platform's `/v1/tunnel` URL and the project's JWKS URL (the platform UI shows the values). With
   k0rdent, one MultiClusterService can install it on every cluster, the token coming from a Secret per cluster
   through `templateResourceRefs`.
3. **Create the sandbox** after replacing the `CHANGE-ME` values in [platform/sandbox.yaml](../platform/sandbox.yaml).
   The model needs a large context window: k0an's instructions and about 90 tool definitions come with every request,
   so an 8K window fails on the first message. Use 32K or more, 128K for long investigations:

   ```bash
   nexusctl sandbox create --project <project> -f platform/sandbox.yaml
   ```

4. **Grant read access.** The relay acts as the user `sandbox:<sandbox id>` (`nexusctl sandbox get <name>` shows the
   id). On every cluster, apply `deploy/rbac/k0an-reader-roles.yaml` and bind `k0an-reader` to that user:

   ```bash
   kubectl create clusterrolebinding k0an-reader-sandbox --clusterrole=k0an-reader --user=sandbox:<sandbox id>
   ```

5. **Open the Web UI.** `nexusctl sandbox get <name> -o json` lists its address under `exposedPorts`, such as
   `https://<slug>.sbx.<platform host>`. The port is private, so the platform asks for your sign-in. Ask "what clusters
   can you reach?". [Using k0an](using.md) shows what to do next.

The relay may impersonate any user on its cluster, so a registered cluster trusts the platform's signed requests;
k0an stays read-only because the platform asserts the sandbox's identity and only `k0an-reader` is bound to it.

## k0rdent console (optional)

Set `K0AN_CONSOLE_URL` and `K0AN_CONSOLE_TOKEN` to add the console's MCP tools, scoped to the token's user.
