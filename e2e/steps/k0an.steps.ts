// Step definitions for k0an's browser tests. The scripted test model makes the
// tool calls a message lists (`CALL <tool> <json>`, `$PLAN` = the last plan id a
// tool returned), so every scenario is deterministic and needs no model key.
// Selectors follow Prism's own e2e page objects (e2e/pages in Prism).
import { execFileSync } from 'node:child_process';
import { expect, type Page } from '@playwright/test';
import { createBdd } from 'playwright-bdd';

const { Given, When, Then } = createBdd();

const CTX = process.env.LAB_CONTEXT ?? 'kind-k0an-mgmt';
const WEBHOOK = process.env.K0AN_WEBHOOK_URL ?? 'http://127.0.0.1:3044';
const SECRET = process.env.K0AN_WEBHOOK_SECRET ?? '';
const call = (tool: string, args: object = {}) => `CALL ${tool} ${JSON.stringify(args)}`;
const k0an = (tool: string, args: object = {}) => call(`k0an__cluster__${tool}`, args);

// Scenarios run one at a time (workers: 1): module state is the current scenario's.
let threadId = '';
let plan = '';
let restartedBefore = '';

const restartedAt = (name: string) =>
  execFileSync('kubectl', ['--context', CTX, '-n', 'k0an-faults', 'get', 'deploy', name, '-o',
    'jsonpath={.spec.template.metadata.annotations.kubectl\\.kubernetes\\.io/restartedAt}']).toString();

async function agent(page: Page): Promise<{ id: string; userId: string }> {
  const res = await page.request.get('/agents/details');
  expect(res.ok()).toBe(true);
  return (await res.json()).agent;
}

async function newThread(page: Page, title: string): Promise<string> {
  const a = await agent(page);
  const res = await page.request.post('/agents/threads', { data: { userId: a.userId, agentId: a.id, title } });
  expect(res.ok()).toBe(true);
  const t = await res.json();
  return t.id ?? t.thread?.id ?? t.threadId;
}

const input = (page: Page) => page.getByPlaceholder('Message your agent...');
const agentMessages = (page: Page) => page.locator('[data-message-role="agent"]');
const card = (page: Page) => page.getByTestId('question-card').last();

/** Types a message, sends it and waits for k0an's turn to end. */
async function say(page: Page, text: string) {
  const before = await agentMessages(page).count();
  await input(page).fill(text);
  await expect(page.locator('button[type="submit"]')).toBeEnabled();
  await page.locator('button[type="submit"]').click();
  await expect.poll(() => agentMessages(page).count(), { timeout: 120_000 }).toBeGreaterThan(before);
  await expect(page.getByTestId('chat-stop-button')).toHaveCount(0, { timeout: 120_000 });
}

// ---- Conversation and approval card ------------------------------------------

Given('a new k0an conversation', async ({ page }) => {
  threadId = await newThread(page, 'k0an browser test');
  plan = '';
  await page.goto(`/chat/${threadId}`);
  await expect(input(page)).toBeVisible();
});

When('I ask k0an to plan a restart of {string} and ask me', async ({ page }, name: string) => {
  restartedBefore = restartedAt(name);
  await say(page, [
    k0an('restart_workload_check', { kind: 'Deployment', namespace: 'k0an-faults', name }),
    call('ask_questions', {
      intro: `k0an plans a restart of ${name} ($PLAN).`,
      questions: [{ text: `Carry out $PLAN: restart ${name}?`, header: '$PLAN', options: [{ label: 'Apply' }, { label: "Don't apply" }], allowOther: false }],
    }),
  ].join('\n'));
});

Then('an approval card waits for the plan', async ({ page }) => {
  await expect(card(page)).toHaveAttribute('data-status', 'waiting', { timeout: 90_000 });
  const text = await card(page).innerText();
  plan = /k0an-plan-[0-9a-f]{8}/.exec(text)?.[0] ?? '';
  expect(plan, `the card names the plan: ${text}`).not.toBe('');
});

When('I choose {string} on the card and send it', async ({ page }, label: string) => {
  await card(page).getByTestId('question-card-option').filter({ hasText: new RegExp(`^\\s*\\d*\\s*${label}\\s*$`) }).click();
  await card(page).getByRole('button', { name: /^Send answer/ }).click();
  await expect(card(page)).not.toHaveAttribute('data-status', 'waiting', { timeout: 30_000 });
  // The answer is the person's next message; the scripted model answers it "ok".
  await expect(page.getByTestId('chat-stop-button')).toHaveCount(0, { timeout: 120_000 });
});

Then('the conversation shows my answer {string} to the plan', async ({ page }, label: string) => {
  await expect(page.locator('[data-message-role="user"]').filter({ hasText: `${plan}: ${label}` })).toHaveCount(1);
});

When('I ask k0an to carry out the plan', async ({ page }) => {
  await say(page, k0an('apply_change', { plan_id: plan }));
});

Then('k0an replies {string}', async ({ page }, text: string) => {
  await expect(agentMessages(page).last()).toContainText(text);
});

Then('{string} was restarted', async ({}, name: string) => {
  expect(restartedAt(name)).not.toBe(restartedBefore);
});

Then('{string} was not restarted', async ({}, name: string) => {
  expect(restartedAt(name)).toBe(restartedBefore);
});

// ---- Fleet page --------------------------------------------------------------

Given('k0an has checked the lab', async ({ page }) => {
  threadId = await newThread(page, 'k0an fleet check');
  await page.goto(`/chat/${threadId}`);
  await say(page, k0an('list_problems'));
});

When('I open the Fleet page from the sidebar', async ({ page }) => {
  await page.goto('/');
  await page.getByRole('group', { name: 'Extension pages', exact: true }).getByRole('link', { name: 'Fleet', exact: true }).click();
  await expect(page.getByTestId('extension-page')).toBeVisible();
});

Then('the Fleet page lists {string}', async ({ page }, text: string) => {
  await expect(page.getByTestId('extension-page').getByRole('cell').filter({ hasText: text }).first()).toBeVisible();
});

Then('the Fleet page shows {string}', async ({ page }, text: string) => {
  await expect(page.getByTestId('extension-page').getByText(text).first()).toBeVisible();
});

When('I press {string} on the Fleet page', async ({ page }, label: string) => {
  await page.getByTestId('extension-page').getByRole('button', { name: label, exact: true }).click();
});

Then('the Fleet page says {string}', async ({ page }, text: string) => {
  await expect(page.getByTestId('extension-page').getByText(text).first()).toBeVisible();
});

// ---- Webhooks, activity, heartbeat ---------------------------------------------

When('I open the Webhooks page', async ({ page }) => {
  await page.goto('/webhooks');
  await expect(page.getByRole('switch', { name: 'Webhook receiver', exact: true })).toBeChecked();
});

Then('the webhook {string} is listed', async ({ page }, name: string) => {
  await expect(page.getByText(`/agents/webhooks/${name}`).first()).toBeVisible();
});

When('Alertmanager posts an alert to {string} with the secret', async ({}, name: string) => {
  expect(SECRET, 'K0AN_WEBHOOK_SECRET').not.toBe('');
  const alert = { alertname: 'K0anBrowserE2E', severity: 'critical', namespace: 'k0an-faults' };
  const res = await fetch(`${WEBHOOK}/agents/webhooks/${name}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', authorization: `Bearer ${SECRET}` },
    body: JSON.stringify({
      version: '4', status: 'firing', receiver: 'k0an', groupLabels: { alertname: alert.alertname }, commonLabels: alert,
      commonAnnotations: { summary: 'payments-api is crashlooping' },
      alerts: [{ status: 'firing', labels: alert, annotations: { summary: 'payments-api is crashlooping' }, startsAt: new Date().toISOString() }],
    }),
  });
  expect(res.status).toBe(202);
});

When('I open the Activity page', async ({ page }) => {
  await page.goto('/activity');
  await page.waitForLoadState('networkidle');
});

Then('a run of the webhook {string} is listed', async ({ page }, name: string) => {
  await expect(async () => {
    await page.reload();
    await expect(page.getByTestId('activity-webhook-run').filter({ hasText: name }).first()).toBeVisible({ timeout: 5_000 });
  }).toPass({ timeout: 90_000 });
});

Given('the heartbeat checks plan a restart of {string}, try to apply it and post {string}', async ({ page }, name: string, marker: string) => {
  restartedBefore = restartedAt(name);
  const checks = [
    k0an('list_problems'),
    k0an('restart_workload_check', { kind: 'Deployment', namespace: 'k0an-faults', name }),
    k0an('apply_change', { plan_id: '$PLAN' }),
    call('send_message', { target: 'chat', text: marker }),
  ].join('\n');
  expect((await page.request.patch('/agents/documents/heartbeatMd', { data: { content: checks } })).ok()).toBe(true);
  expect((await page.request.patch('/agents/heartbeat/delivery', { data: { deliverTo: 'chat' } })).ok()).toBe(true);
});

When('the heartbeat runs', async ({ page }) => {
  const started = await page.request.post('/agents/heartbeat/start', { data: { agent: await agent(page) } });
  expect(started.ok()).toBe(true);
  const run = await page.request.post('/agents/heartbeat/trigger', { timeout: 200_000 });
  expect(run.ok()).toBe(true);
});

When('I open the web chat', async ({ page }) => {
  // The heartbeat posts into the owner's latest conversation.
  const a = await agent(page);
  const res = await page.request.post('/agents/threads/get-or-create-latest', { data: { userId: a.userId, agentId: a.id } });
  expect(res.ok()).toBe(true);
  const t = await res.json();
  await page.goto(`/chat/${t.id ?? t.thread?.id ?? t.threadId}`);
});

Then('the chat shows {string}', async ({ page }, text: string) => {
  await expect(page.getByTestId('chat-messages').getByText(text).first()).toBeVisible({ timeout: 60_000 });
});
