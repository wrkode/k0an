# Using k0an

k0an is an agent with its own Web UI. It doesn't live inside another product's pages. You talk to it in the Web
UI or in a chat channel. Between conversations it keeps checking your clusters and tells you what changed.

## The Web UI

| Where k0an runs | Address |
|---|---|
| Mirantis Agent Platform | The sandbox's `web` port: `nexusctl sandbox get <name> -o json` shows it under `exposedPorts`. The platform asks for your sign-in. |
| Kubernetes (chart) | Port 3003 of the Service, behind the authenticating proxy you put in front of it ([Install](install.md)). |

The first conversation is onboarding. k0an checks which clusters it can reach, then asks:

- which clusters matter and which run production;
- whether it may change anything;
- where reports should go;
- how often to check.

It turns your answers into its heartbeat checks and scheduled reports.

In the Web UI you can:

- **Chat.** Ask "what's wrong?", "why is ClusterDeployment `kcm-system/map` not Ready?" or "is gpu-k0s ready for
  the next k0rdent release?". k0an picks the cluster from the question. Each answer says which cluster the data came
  from.
- **Fleet.** The sidebar page shows each management cluster's problems by severity, what is new or cleared since
  the last check, and a trend. **Check now** runs a sweep ([Alerts and Fleet](alerts.md#fleet-page)).
- **Approve changes.** k0an is read-only unless you turn on change tools. With them on, it proposes a change and
  shows the dry run. It applies the change only after you click **Apply** in the question card ([Guardrails](guardrails.md)).
- **Read past work.** Heartbeat findings, alert investigations and scheduled reports are kept as conversations,
  so you can ask follow-up questions in them.

## When nobody is watching

- **Heartbeat.** A sweep of every cluster, every 8 hours by default. It reports only what changed.
- **Scheduled tasks.** For example, a daily health report or a weekly upgrade-readiness report. Ask for one in chat.
- **Alerts.** Alertmanager pushes alerts to k0an, or k0an polls it. k0an investigates each new alert read-only and
  posts what it found ([Alerts and Fleet](alerts.md)).

These runs never change a cluster. At most, they recommend a change for a person to approve.

## Chat channels

Prism can also deliver k0an's reports to Slack or Microsoft Teams, and people can chat with k0an there:

- **Slack** needs a bot token and an app token (`SLACK_BOT_TOKEN`, `SLACK_APP_TOKEN`).
- **Teams** needs `TEAMS_APP_ID`, `TEAMS_APP_PASSWORD` and `TEAMS_APP_TENANT_ID`, and Teams must be able to reach
  k0an's Teams port.

On Mirantis Agent Platform:

- Add the chat service's hosts to the sandbox policy's `allowedDomains`.
- Teams can't reach a private sandbox port.

## From the k0rdent console

The console has its own assistant for the page you are looking at. k0an complements it: it keeps watching and
handles follow-up that outlives a page visit. Two ways to connect them:

- **k0an uses the console.** Set `K0AN_CONSOLE_URL` and `K0AN_CONSOLE_TOKEN`, and k0an gets the console's MCP tools
  ([Install](install.md#k0rdent-console-optional)).
- **The console links to k0an.** A console page can link to k0an's Web UI address. Prism's Web UI has no way to
  open with a question filled in, so such a link opens k0an, and the operator asks the question there.
