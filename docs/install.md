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

1. On the management cluster, create k0an's identity and token as described above.
2. Replace the `CHANGE-ME` values in [platform/sandbox.yaml](../platform/sandbox.yaml): the API server host,
   and the inference provider your install offers.
3. Create the sandbox:

   ```bash
   export K0AN_KUBE_TOKEN=<token>
   nexusctl sandbox create --project <project> -f platform/sandbox.yaml
   ```

4. Open `https://web--<sandbox>.<sandbox host>` and ask "what clusters can you reach?".

The platform keeps the token out of the sandbox: k0an sees a placeholder, and the platform's egress proxy adds the
real token to requests to the API server. Only the hosts in the policy's `allowedDomains` are reachable.

If MAP has a Prism Agent sandbox running, `nexusctl sandbox export <name>` shows the settings the platform's Prism
template uses. Compare them with `sandbox.yaml` if model access doesn't work.

## k0rdent console (optional)

Set `K0AN_CONSOLE_URL` and `K0AN_CONSOLE_TOKEN` to add the console's MCP tools, scoped to the token's user.
