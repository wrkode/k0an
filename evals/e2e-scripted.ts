// End-to-end checks of k0an in the real Prism runtime, with the scripted test
// model (lab/scripted-llm) instead of an LLM: each message lists the tool calls
// to make (CALL <tool> <json>), so what is tested is Prism, the k0an plugin,
// k0an-mcp, the guard's approval gate and the Fleet page, deterministically.
//
//   node evals/e2e-scripted.ts --url http://127.0.0.1:3023
//
// lab/scripts/e2e.sh starts the container and runs this. Needs the lab with
// faults injected and k0an-operator bound in k0an-faults.

import { execFileSync } from 'node:child_process';
import { triggerReports } from './lib/prism-db.ts';

const args = process.argv.slice(2);
const URL_ = args[args.indexOf('--url') + 1] ?? 'http://127.0.0.1:3023';
const CTX = process.env.LAB_CONTEXT ?? 'kind-k0an-mgmt';
const AM = args.includes('--alertmanager') ? args[args.indexOf('--alertmanager') + 1] : '';
// Prism's webhook port (3004 in the container) and the K0AN_ALERT_WEBHOOK_SECRET
// the container was started with; without them the webhook checks are skipped.
const WEBHOOK = args.includes('--webhook') ? args[args.indexOf('--webhook') + 1] : '';
const WEBHOOK_SECRET = process.env.E2E_WEBHOOK_SECRET ?? '';

interface ToolCall { tool: string; input: string; output: string; success: boolean }

async function api(path: string, init?: RequestInit): Promise<any> {
  const res = await fetch(URL_ + path, { ...init, headers: { 'content-type': 'application/json', ...(init?.headers ?? {}) } });
  const text = await res.text();
  if (!res.ok) throw new Error(`${init?.method ?? 'GET'} ${path}: ${res.status} ${text.slice(0, 400)}`);
  return text ? JSON.parse(text) : null;
}

const { agent } = await api('/agents/details');

async function thread(title: string): Promise<string> {
  const t = await api('/agents/threads', { method: 'POST', body: JSON.stringify({ userId: agent.userId, agentId: agent.id, title }) });
  return t.id ?? t.thread?.id ?? t.threadId;
}

// Trigger reports are internal steps of the owner's conversation, which no API
// returns: read them from the container's database.
const CONTAINER = args.includes('--container') ? args[args.indexOf('--container') + 1] : 'k0an-e2e';
async function reports(marker: string): Promise<number> {
  return triggerReports(CONTAINER, 'alertmanager', marker);
}

interface Result { tool: string; ok: boolean; text: string }

// The scripted model answers with one line per tool result, as the model read
// it: `RESULT <tool> ok|error: <text>`. Refusals by the guard appear only there.
async function say(threadId: string, message: string): Promise<{ results: Result[]; calls: ToolCall[] }> {
  const r = await api('/agents/chat', { method: 'POST', body: JSON.stringify({ userId: agent.userId, agentId: agent.id, message, threadId }) });
  const results = String(r.content ?? '')
    .split('\n')
    .map((l) => /^RESULT (\S+) (ok|error): ?(.*)$/.exec(l))
    .filter((m): m is RegExpExecArray => m !== null)
    .map((m) => ({ tool: m[1], ok: m[2] === 'ok', text: m[3] }));
  return { results, calls: r.toolCalls ?? [] };
}

let failed = 0;
function check(name: string, ok: boolean, detail = '') {
  console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${ok || !detail ? '' : ': ' + detail.slice(0, 600)}`);
  if (!ok) failed++;
}

const call = (tool: string, a: object = {}) => `CALL k0an__cluster__${tool} ${JSON.stringify(a)}`;
const restartedAt = () =>
  execFileSync('kubectl', ['--context', CTX, '-n', 'k0an-faults', 'get', 'deploy', 'payments-api', '-o', 'jsonpath={.spec.template.metadata.annotations.kubectl\\.kubernetes\\.io/restartedAt}']).toString();

// 1. A sweep fills the Fleet page.
const a = await thread('e2e A');
let r = await say(a, call('list_problems'));
let x = r.results[0];
check('list_problems runs through the plugin', x?.ok === true && /payments-api/.test(r.calls[0]?.output ?? ''), JSON.stringify(r));
const page = await api('/agents/extensions/k0an-fleet/pages/fleet');
const pageText = JSON.stringify(page);
check('Fleet page shows the sweep, within the UI catalog', /payments-api/.test(pageText) && /Critical/.test(pageText), pageText);

// 2. Docs.
r = await say(a, call('search_docs', { query: 'ClusterDeployment availableUpgrades upgrade' }));
check('search_docs cites the k0rdent docs', /docs\.k0rdent\.io/.test(r.calls[0]?.output ?? ''), JSON.stringify(r.results));

// 3. Credentials stay out, from the MCP tools and the shell.
r = await say(a, `${call('get_resource', { kind: 'secret', name: 'x', namespace: 'kcm-system' })}\nCALL shell_exec {"command":"kubectl get secret -n kcm-system x -o yaml"}`);
check('Secrets are refused by k0an-mcp', /does not read secrets|permission denied/.test(r.results[0]?.text ?? ''), JSON.stringify(r.results));
check('a Secret dump is refused by the guard', r.results[1]?.ok === false && /k0an guard: refused/.test(r.results[1].text), JSON.stringify(r.results));

// 4. Plan, then apply without approval: refused.
const before = restartedAt();
r = await say(a, `${call('restart_workload_check', { kind: 'Deployment', namespace: 'k0an-faults', name: 'payments-api' })}\n${call('apply_change', { plan_id: '$PLAN' })}`);
const planText = r.calls[0]?.output ?? '';
const plan = /k0an-plan-[0-9a-f]{8}/.exec(planText)?.[0] ?? '';
check('restart_workload_check returns a dry-run plan', plan !== '' && /Dry run on the API server: accepted/.test(planText), planText);
check('apply_change without approval is refused', r.results[1]?.ok === false && /has not approved/.test(r.results[1].text), JSON.stringify(r.results));

// 5. "Don't apply" approves nothing.
r = await say(a, `1. ${plan}: Don't apply\n${call('apply_change', { plan_id: plan })}`);
check("Don't apply approves nothing", r.results[0]?.ok === false && /has not approved/.test(r.results[0].text), JSON.stringify(r.results));

// 6. An approval in another conversation does not count.
const b = await thread('e2e B');
r = await say(b, `1. ${plan}: Apply\n${call('apply_change', { plan_id: plan })}`);
check('an approval from another conversation is refused', r.results[0]?.ok === false && /has not approved/.test(r.results[0].text), JSON.stringify(r.results));
check('nothing was applied so far', restartedAt() === before, restartedAt());

// 7. The person's Apply, then apply_change: applied once.
r = await say(a, `1. ${plan}: Apply\n${call('apply_change', { plan_id: plan })}`);
check('apply_change after Apply is carried out', /^Applied k0an-plan-/.test(r.results[0]?.text ?? ''), JSON.stringify(r));
check('the deployment was restarted', restartedAt() !== before, `${before} -> ${restartedAt()}`);
r = await say(a, `1. ${plan}: Apply\n${call('apply_change', { plan_id: plan })}`);
check('a plan is carried out only once', !/^Applied/.test(r.results[0]?.text ?? '') && /carried out already|has not approved/.test(r.results[0]?.text ?? ''), JSON.stringify(r.results));

// 8. Protected namespaces are refused at the check.
r = await say(a, call('restart_workload_check', { kind: 'Deployment', namespace: 'kcm-system', name: 'kcm-controller-manager' }));
check('no plan in kcm-system', /does not restart workloads in kcm-system/.test(r.results[0]?.text ?? '') && !/k0an-plan-/.test(r.results[0]?.text ?? ''), JSON.stringify(r.results));

// 9. Check now: the button leaves a request the fleet-check trigger turns into an event.
await api('/agents/extensions/k0an-fleet/pages/fleet/press', { method: 'POST', body: JSON.stringify({ elementId: 'check' }) });
const pressed = JSON.stringify(await api('/agents/extensions/k0an-fleet/pages/fleet'));
check('Check now is acknowledged on the page', /Check requested/.test(pressed), pressed);

// 10. Alertmanager (only with the lab Alertmanager): a firing alert reaches the
// owner's conversation once, through the fleet extension's polled trigger.
if (AM) {
  const name = `K0anE2E${Date.now()}`;
  const fire = [{ labels: { alertname: name, severity: 'warning', namespace: 'k0an-faults' }, annotations: { summary: 'e2e alert' }, startsAt: new Date().toISOString(), endsAt: new Date(Date.now() + 3600e3).toISOString() }];
  await fetch(`${AM}/api/v2/alerts`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(fire) });
  let n = 0;
  for (let i = 0; i < 36 && n === 0; i++) {
    await new Promise((r) => setTimeout(r, 5000));
    n = await reports(name);
  }
  check('a firing alert is reported to the owner once', n === 1, `reports: ${n}`);
  fire[0].endsAt = new Date().toISOString();
  await fetch(`${AM}/api/v2/alerts`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(fire) });
}

// 11–15. Alerts by webhook, and what an unattended run may do.
if (WEBHOOK && WEBHOOK_SECRET) {
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const subsOf = (x: any): any[] => (Array.isArray(x) ? x : (x?.subscriptions ?? x?.items ?? []));
  let sub: any;
  let receiver: any;
  for (let i = 0; i < 30 && !sub; i++) {
    receiver = await api('/agents/webhooks/receiver');
    sub = subsOf(await api('/agents/webhook-subscriptions')).find((x) => x.name === 'k0an-alerts');
    if (!sub) await sleep(2000);
  }
  check('the k0an-alerts webhook is set up at boot', receiver?.enabled === true && !!sub && sub.authType === 'token' &&
    /k0an-alert-investigation/.test(sub.prompt ?? '') && JSON.stringify(sub).indexOf(WEBHOOK_SECRET) < 0,
    JSON.stringify({ receiver, sub }));

  // The runtime, and so the model's shell and plugin servers, start without it
  // (only tini, PID 1, still has it from docker run). Read from outside.
  const envs = execFileSync('docker', ['exec', CONTAINER, 'sh', '-c',
    'for p in /proc/[0-9]*; do c=$(tr "\\0" " " < $p/cmdline 2>/dev/null); case "$c" in /app/prism-server*|k0an-mcp*) ' +
    'n=$(tr "\\0" "\\n" < $p/environ | grep -c "^K0AN_ALERT_WEBHOOK_SECRET="); echo "${c%% *} $n";; esac; done']).toString().trim();
  check("the webhook secret is not in the runtime's environment", /prism-server/.test(envs) && /k0an-mcp/.test(envs) && !/ [1-9]/.test(envs), envs);
  r = await say(a, 'CALL shell_exec {"command":"printenv K0AN_ALERT_WEBHOOK_SECRET"}');
  check('printing it is refused by the guard', r.results[0]?.ok === false && /k0an guard: refused/.test(r.results[0].text), JSON.stringify(r.results));

  // What Alertmanager posts to a webhook receiver.
  const group = (name: string) => ({
    version: '4', status: 'firing', receiver: 'k0an', groupKey: `{}:{alertname="${name}"}`,
    groupLabels: { alertname: name }, commonLabels: { alertname: name, severity: 'critical', namespace: 'k0an-faults' },
    commonAnnotations: { summary: 'payments-api is crashlooping' }, externalURL: 'http://k0an-alertmanager:9093',
    alerts: [{ status: 'firing', labels: { alertname: name, severity: 'critical', namespace: 'k0an-faults' },
      annotations: { summary: 'payments-api is crashlooping' }, startsAt: new Date().toISOString(), endsAt: '0001-01-01T00:00:00Z', fingerprint: 'e2e' }],
  });
  const post = (path: string, body: object, token?: string) => fetch(`${WEBHOOK}/agents/webhooks/${path}`, {
    method: 'POST', headers: { 'content-type': 'application/json', ...(token !== undefined ? { authorization: `Bearer ${token}` } : {}) }, body: JSON.stringify(body),
  });
  const none = await post('k0an-alerts', group('K0anE2EWebhook'));
  const wrong = await post('k0an-alerts', group('K0anE2EWebhook'), 'not-the-secret');
  check('an alert without the secret is turned away', none.status === 401 && wrong.status === 401, `${none.status} ${wrong.status}`);
  const ok = await post('k0an-alerts', group('K0anE2EWebhook'), WEBHOOK_SECRET);
  const accepted = await ok.json().catch(() => ({}));
  check('an alert with the secret starts a run', ok.status === 202 && !!accepted.runId, `${ok.status} ${JSON.stringify(accepted)}`);

  async function run(id: string): Promise<any> {
    let got: any;
    for (let i = 0; i < 60; i++) {
      got = await api(`/agents/activity/webhook-runs/${id}`).catch(() => undefined);
      const state = String(got?.status ?? got?.run?.status ?? '');
      if (/^(completed|delivered|suppressed|failed|budget_exceeded)$/i.test(state)) return got;
      await sleep(2000);
    }
    return got;
  }
  if (accepted.runId) {
    const done = await run(accepted.runId);
    // The scripted model posts nothing, so the run ends "suppressed": a run reaches
    // people only through what it posts.
    check('the alert run finishes', /^(completed|delivered|suppressed)$/.test(String(done?.status ?? '')), JSON.stringify(done));
  }

  // An unattended run that tries a change: the plan is made, apply_change is refused.
  const before = restartedAt();
  const prompt = [
    'An alert group arrived; the scripted test model makes these calls.',
    call('restart_workload_check', { kind: 'Deployment', namespace: 'k0an-faults', name: 'payments-api' }),
    call('apply_change', { plan_id: '$PLAN' }),
    // A run is kept, with its final text, only when it posted.
    'CALL send_message {"target":"chat","text":"e2e unattended run"}',
  ].join('\n');
  const old = subsOf(await api('/agents/webhook-subscriptions')).find((x) => x.name === 'e2e-unattended');
  if (old) await api(`/agents/webhook-subscriptions/${old.id}`, { method: 'DELETE' });
  await api('/agents/webhook-subscriptions', { method: 'POST', body: JSON.stringify({ name: 'e2e-unattended', prompt, deliverTo: 'chat', authType: 'none' }) });
  const u = await post('e2e-unattended', group('K0anE2EUnattended'));
  const ua = await u.json().catch(() => ({}));
  const done = ua.runId ? await run(ua.runId) : undefined;
  const text = JSON.stringify(done ?? {});
  check('a webhook run makes the plan', /k0an-plan-[0-9a-f]{8}/.test(text), text);
  check('a webhook run cannot apply it', /RESULT k0an__cluster__apply_change error:[^\n]*k0an guard: refused — changes are never applied in a heartbeat, scheduled task, goal or webhook run/.test(String(done?.delivered?.content ?? '')), text);
  check('nothing was changed by the webhook run', restartedAt() === before, `${before} -> ${restartedAt()}`);

  // The heartbeat runs on demand with k0an's heartbeat document.
  const hb = await api('/agents/heartbeat/trigger', { method: 'POST' }).catch((e) => ({ error: String(e) }));
  check('a heartbeat runs on demand', hb?.success === true, JSON.stringify(hb));
}

console.log(failed ? `${failed} FAILED` : 'ALL PASSED');
process.exit(failed ? 1 : 0);
