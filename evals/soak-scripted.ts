// Soak test of k0an's deterministic autonomy path in the real Prism runtime,
// with the scripted test model (lab/scripted-llm): faults come and go, the
// fleet is swept on a schedule, alerts fire and resolve, and k0an's container
// is replaced halfway through (same volume, as a pod restart). Checks the
// soak criterion as far as it does not depend on a model: every fault
// is reported once, no duplicates, and state survives the restart.
//
//   node evals/soak-scripted.ts --url http://127.0.0.1:3033 --minutes 30 \
//     [--alertmanager http://127.0.0.1:9093] [--sweep 60] [--restart "<command>"]
//
// lab/scripts/soak.sh starts the container and runs this. Faults are the
// single faults of lab/faults/inject.sh (namespace k0an-soak, Sveltos).
//
// What it reads: the Fleet page (fed by each list_problems result through the
// fleet extension's after-tool hook) and the owner's conversation (where the
// alertmanager trigger's reports land). The sweeps stand in for the heartbeat's
// first step, which is a model's choice; the model's own reporting is not
// tested here (it needs a credential: evals/run.ts).

import { execFileSync } from 'node:child_process';
import { triggerReports } from './lib/prism-db.ts';
import { mkdirSync, writeFileSync } from 'node:fs';

const args = process.argv.slice(2);
const opt = (name: string, dflt: string) => (args.includes(`--${name}`) ? args[args.indexOf(`--${name}`) + 1] : dflt);
const URL_ = opt('url', 'http://127.0.0.1:3033');
const MINUTES = Number(opt('minutes', '30'));
const SWEEP_S = Number(opt('sweep', '60'));
const AM = opt('alertmanager', '');
const RESTART = opt('restart', '');

const FAULTS: { name: string; object: RegExp }[] = [
  { name: 'crashloop', object: /Pod\/k0an-soak\/billing-sync-/ },
  { name: 'image-pull', object: /Pod\/k0an-soak\/search-api-/ },
  { name: 'flux-source', object: /k0an-soak\/partner-charts/ },
  { name: 'cert-issuer', object: /Certificate\/k0an-soak\/portal-tls/ },
  { name: 'sveltos-down', object: /projectsveltos\/addon-controller/ },
  { name: 'velero-stale', object: /Schedule\/k0an-soak\/nightly-apps/ },
  { name: 'sveltos-unreachable', object: /SveltosCluster\/k0an-soak\/edge-07/ },
  // A critical alert is a Fleet problem of its own (list_problems reads the
  // Alertmanager); only with --alertmanager.
  ...(AM ? [{ name: 'critical-alert', object: /alert\/K0anSoakEtcdLatency/ }] : []),
];

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const log = (...a: unknown[]) => console.log(new Date().toISOString().slice(11, 19), ...a);

async function api(path: string, init?: RequestInit): Promise<any> {
  for (let attempt = 0; ; attempt++) {
    try {
      const res = await fetch(URL_ + path, { ...init, headers: { 'content-type': 'application/json', ...(init?.headers ?? {}) } });
      const text = await res.text();
      if (!res.ok) throw new Error(`${init?.method ?? 'GET'} ${path}: ${res.status} ${text.slice(0, 300)}`);
      return text ? JSON.parse(text) : null;
    } catch (e) {
      if (attempt >= 5) throw e;
      await sleep(5000);
    }
  }
}

let agent: { id: string; userId: string } = (await api('/agents/details')).agent;

async function newThread(title: string): Promise<string> {
  const t = await api('/agents/threads', { method: 'POST', body: JSON.stringify({ userId: agent.userId, agentId: agent.id, title }) });
  return t.id ?? t.thread?.id ?? t.threadId;
}

// One sweep thread for the whole soak, so the owner's latest conversation (where
// trigger reports land) stays one thread however long the soak runs.
let sweepThread = await newThread('soak sweeps');

async function sweep(): Promise<boolean> {
  const r = await api('/agents/chat', {
    method: 'POST',
    body: JSON.stringify({ userId: agent.userId, agentId: agent.id, threadId: sweepThread, message: 'CALL k0an__cluster__list_problems {}' }),
  });
  return /RESULT k0an__cluster__list_problems ok/.test(String(r.content ?? ''));
}

interface Row { severity: string; isNew: boolean; object: string; what: string }
interface Page { problems: Row[]; cleared: string[]; checks: number }

async function page(): Promise<Page> {
  const p = await api('/agents/extensions/k0an-fleet/pages/fleet');
  const els = (p.ui ?? p).elements ?? {};
  const problems: Row[] = (els.problems?.props?.rows ?? []).map((r: string[]) => ({ severity: r[0], isNew: r[1] === 'new', object: r[4], what: r[6] }));
  const cleared: string[] = (els.cleared?.props?.rows ?? []).map((r: string[]) => r[2]);
  const checks = (els.trend?.props?.categories ?? []).length;
  return { problems, cleared, checks };
}

// Trigger reports are internal steps of the owner's conversation, which no API
// returns: read them from the container's database.
const CONTAINER = args.includes('--container') ? args[args.indexOf('--container') + 1] : 'k0an-soak';
async function reports(marker: string): Promise<number> {
  return triggerReports(CONTAINER, 'alertmanager', marker);
}

async function alert(name: string, firing: boolean) {
  if (!AM) return;
  const ends = new Date(Date.now() + (firing ? 6 * 3600e3 : 0)).toISOString();
  const body = [{ labels: { alertname: name, severity: 'warning', namespace: 'k0an-soak' }, annotations: { summary: `soak alert ${name}` }, startsAt: new Date().toISOString(), endsAt: ends }];
  await fetch(`${AM}/api/v2/alerts`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
}

function inject(name: string, clear = false): boolean {
  try {
    execFileSync('lab/faults/inject.sh', clear ? ['clear', name] : [name], { stdio: 'pipe' });
    return true;
  } catch (e: any) {
    log(`! ${clear ? 'clear' : 'inject'} ${name} failed: ${String(e.stderr ?? e).trim().split('\n').pop()}`);
    return false;
  }
}

// --- The schedule -----------------------------------------------------------

const T = MINUTES * 60e3;
const step = T / (2 * FAULTS.length);
const runId = Date.now().toString(36);
interface Episode {
  fault: string; object: RegExp; alert: string; injectAt: number; clearAt: number;
  injected: boolean; cleared: boolean;
  seen: number; firstSeen?: number; newMarks: number; absentWhileInjected: number;
  clearedMarks: number; seenAfterClear: number; lastSeen?: number;
}
const episodes: Episode[] = FAULTS.map((f, i) => ({
  fault: f.name, object: f.object, alert: `K0anSoak_${f.name.replace(/-/g, '_')}_${runId}`,
  injectAt: i * step, clearAt: i * step + T / 2,
  injected: false, cleared: false, seen: 0, newMarks: 0, absentWhileInjected: 0, clearedMarks: 0, seenAfterClear: 0,
}));
const restartAt = RESTART ? T / 2 - step / 2 : Infinity;
let restarted = false;
let checksBeforeRestart = 0;
const notes: string[] = [];
let sweeps = 0;
let failedSweeps = 0;

for (const f of FAULTS) inject(f.name, true); // start clean
await sleep(5000);
const start = Date.now();
log(`soak: ${MINUTES} min, sweep every ${SWEEP_S}s, ${FAULTS.length} faults, restart ${RESTART ? `at ${Math.round(restartAt / 60e3)} min` : 'off'}, alerts ${AM ? 'on' : 'off'}`);

while (Date.now() - start < T + 3 * SWEEP_S * 1000) {
  const t = Date.now() - start;
  for (const e of episodes) {
    // A lab API server under load can refuse an apply or a delete: try again
    // on the next round, and count the fault as present until it is gone.
    if (!e.injected && !e.cleared && t >= e.injectAt) {
      if (t >= e.clearAt) { e.cleared = true; notes.push(`${e.fault}: could not be injected, skipped`); continue; }
      e.injected = inject(e.fault);
      if (!e.injected) continue;
      await alert(e.alert, true);
      log(`+ ${e.fault}`);
    }
    if (e.injected && !e.cleared && t >= e.clearAt) {
      if (!inject(e.fault, true)) continue;
      await alert(e.alert, false);
      e.cleared = true;
      log(`- ${e.fault}`);
    }
  }
  if (!restarted && t >= restartAt) {
    checksBeforeRestart = (await page()).checks;
    log('restarting k0an (same volume)');
    execFileSync('bash', ['-c', RESTART], { stdio: 'inherit' });
    agent = (await api('/agents/details')).agent;
    sweepThread = await newThread('soak sweeps (after restart)');
    restarted = true;
    const after = await page();
    if (after.checks < Math.min(checksBeforeRestart, 2)) notes.push(`restart: the Fleet trend had ${checksBeforeRestart} checks before and ${after.checks} after`);
  }

  sweeps++;
  if (!(await sweep())) { failedSweeps++; log('! sweep failed'); }
  const p = await page();
  for (const e of episodes) {
    if (!e.injected) continue;
    const rows = p.problems.filter((r) => e.object.test(r.object));
    const present = rows.length > 0;
    if (!e.cleared) {
      if (present) {
        e.seen++;
        e.firstSeen ??= sweeps;
        e.lastSeen = sweeps;
        if (rows.some((r) => r.isNew)) e.newMarks++;
      } else if (e.firstSeen !== undefined) {
        e.absentWhileInjected++;
      }
    } else {
      if (present) e.seenAfterClear++;
      if (p.cleared.some((o) => e.object.test(o))) e.clearedMarks++;
    }
  }
  const next = start + sweeps * SWEEP_S * 1000;
  await sleep(Math.max(1000, next - Date.now()));
}

// Allow the alertmanager trigger (every 2 min) one more poll before counting.
if (AM) await sleep(130e3);

// --- Verdict ------------------------------------------------------------------

const results: { check: string; pass: boolean; detail: string }[] = [];
const check = (name: string, pass: boolean, detail: string) => { results.push({ check: name, pass, detail }); log(`${pass ? 'PASS' : 'FAIL'} ${name}${pass ? '' : `: ${detail}`}`); };

for (const e of episodes) {
  if (!e.injected) continue;
  check(`${e.fault}: appears on the Fleet page`, e.seen > 0, `seen in ${e.seen} sweeps`);
  check(`${e.fault}: marked new exactly once`, e.newMarks === 1, `marked new in ${e.newMarks} sweeps`);
  check(`${e.fault}: never dropped while present`, e.absentWhileInjected <= 1, `absent in ${e.absentWhileInjected} sweeps after first seen (one is allowed for a pod being replaced)`);
  check(`${e.fault}: shown as cleared after it was removed`, e.clearedMarks === 1, `in the Cleared table for ${e.clearedMarks} sweeps`);
  if (AM) {
    const n = await reports(e.alert);
    check(`${e.fault}: its alert reported to the owner once`, n === 1, `${n} reports`);
  }
}
check('sweeps ran', failedSweeps === 0 && sweeps > 0, `${failedSweeps} of ${sweeps} failed`);
if (RESTART) check('k0an was restarted mid-soak', restarted, 'no restart');
for (const n of notes) check(n, !n.startsWith('restart:'), n);

const failed = results.filter((r) => !r.pass).length;
mkdirSync('evals/results', { recursive: true });
const file = `evals/results/soak-${new Date().toISOString().replace(/[:.]/g, '-')}.json`;
writeFileSync(file, JSON.stringify({ minutes: MINUTES, sweepSeconds: SWEEP_S, sweeps, restarted, alerts: !!AM, episodes, results }, (k, v) => (v instanceof RegExp ? v.source : v), 2));
log(`${failed ? `${failed} FAILED` : 'ALL PASSED'} (${results.length} checks, report ${file})`);
process.exit(failed ? 1 : 0);
