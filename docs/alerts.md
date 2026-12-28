# Alerts and Fleet

k0an investigates alerts as they fire. Each investigation is read-only (skill `k0an-alert-investigation`), and its
findings go to the channel you choose.

## Webhook (push)

1. Set `K0AN_ALERT_WEBHOOK_SECRET` to a random string. With the chart, put it in `existingSecret`. At boot, k0an
   turns on Prism's webhook receiver and creates the `k0an-alerts` subscription. Then the entrypoint removes the
   variable, so the model never sees it. `K0AN_ALERT_WEBHOOK_DELIVER` picks the channel: `all` (default), `chat`,
   `slack` or `teams`.
2. Expose port 3004 to Alertmanager only.
3. Add a receiver to Alertmanager:

   ```yaml
   receivers:
     - name: k0an
       webhook_configs:
         - url: https://<k0an>/agents/webhooks/k0an-alerts
           send_resolved: true
           http_config:
             authorization:
               type: Bearer
               credentials_file: /etc/alertmanager/k0an-webhook-secret
   ```

Webhook runs are unattended, so the guard refuses every change in them. An alert can lead to a recommendation,
never to an action. To rotate the secret, change the variable and restart k0an.

## Polling (pull)

Use polling when Alertmanager can't reach k0an. Set `K0AN_ALERTMANAGER_URL` and, if needed,
`K0AN_ALERTMANAGER_TOKEN`. The `k0an-fleet` extension then polls every two minutes and hands each newly firing alert
to k0an. The same URL also enables `list_alerts`, and adds critical alerts to every `list_problems` sweep.

### Through the platform's relay

On Mirantis Agent Platform, Alertmanager can't post to the sandbox: its address needs a platform sign-in. Poll it
instead, through the relay of the cluster it runs on, with the Kubernetes service proxy:

1. On that cluster, let the sandbox's user read the Alertmanager Service through the proxy, and nothing else:

   ```yaml
   kind: Role                    # namespace kof
   rules:
     - apiGroups: [""]
       resources: ["services/proxy"]
       resourceNames: ["vmalertmanager-cluster:9093", "vmalertmanager-cluster"]
       verbs: ["get"]
   ```

   Bind it to `sandbox:<sandbox id>` with a RoleBinding.
2. Set, with the server address and credential placeholder from that cluster's entry in the sandbox's kubeconfig
   (`kubectl config view`):

   ```yaml
   K0AN_ALERTMANAGER_URL: <server>/api/v1/namespaces/kof/services/vmalertmanager-cluster:9093/proxy
   K0AN_ALERTMANAGER_TOKEN: __lens_cred:cluster-<id>__
   ```

   The placeholder is not a secret: the platform swaps it for the real credential on the way out.

## Fleet page

**Fleet** in the Web UI sidebar shows what is wrong on each management cluster: problems by severity, what is new
and what has cleared since the last check, and a trend. It is updated by every full `list_problems` sweep: each
heartbeat, each "what's wrong?" question, and the **Check now** button.

- A problem keeps its identity while the same object has it, so each fault shows as new once and as cleared once.
- A sweep that could not read everything is partial. Problems it couldn't see are kept, not marked cleared.
