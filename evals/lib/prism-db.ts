// Reads a k0an test container's Prism database (a copy), for what the runtime
// stores but no API returns: extension trigger reports are stored as internal
// steps of the owner's conversation, hidden from every client by design.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';

const DATA = '/home/node/.prism';

// How many trigger reports of `trigger` mention `marker` (each report is one
// stored message; the same events are never stored twice by Prism).
export function triggerReports(container: string, trigger: string, marker: string): number {
  const dir = mkdtempSync(join(tmpdir(), 'k0an-db-'));
  try {
    for (const f of ['agent.db', 'agent.db-wal', 'agent.db-shm']) {
      try {
        execFileSync('docker', ['cp', `${container}:${DATA}/${f}`, join(dir, f)], { stdio: 'pipe' });
      } catch {
        if (f === 'agent.db') throw new Error(`cannot copy ${DATA}/agent.db from ${container}`);
      }
    }
    const db = new DatabaseSync(join(dir, 'agent.db'), { readOnly: true });
    const row = db
      .prepare("SELECT count(*) AS n FROM conversation_messages WHERE id LIKE 'extension-trigger-%' AND instr(content, ?) > 0 AND instr(content, ?) > 0")
      .get(`The trigger \`${trigger}\``, marker) as { n: number };
    db.close();
    return Number(row.n);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
