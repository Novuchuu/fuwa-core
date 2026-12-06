/*
 * After a sync: a fingerprint both devices can compare, a local note when they differ, and a short-lived
 * snapshot so a large incoming change can be undone. The snapshot and the notes stay on this device.
 * They are not part of the synced data and they are not a backup.
 */
import { bury, emptyClock, same, touch, type Clock } from './merge';

const FP = '_fp';

/** JSON with object keys sorted, so the same data always hashes the same. */
function stable(v: unknown): string {
  if (Array.isArray(v)) return '[' + v.map(stable).join(',') + ']';
  if (v && typeof v === 'object') {
    const o = v as Record<string, unknown>;
    return (
      '{' +
      Object.keys(o)
        .filter((k) => k !== FP && o[k] !== undefined)
        .sort()
        .map((k) => JSON.stringify(k) + ':' + stable(o[k]))
        .join(',') +
      '}'
    );
  }
  return JSON.stringify(v ?? null);
}

/** Drop the sync fingerprint key. The hash is of the data, not of the hash. */
export function withoutFingerprint<T>(data: T): T {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return data;
  if (!(FP in (data as object))) return data;
  const copy = { ...(data as Record<string, unknown>) };
  delete copy[FP];
  return copy as T;
}

/** SHA-256 of the data, as hex. Key order does not matter. `_fp` is ignored. */
export async function fingerprint(data: unknown): Promise<string> {
  const bytes = new TextEncoder().encode(stable(data));
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/** Put the fingerprint on a copy for the wire. The saved document stays without it. */
export async function withFingerprint(data: unknown): Promise<{ text: string; fp: string }> {
  const body = withoutFingerprint(data);
  const fp = await fingerprint(body);
  const wire = body && typeof body === 'object' && !Array.isArray(body) ? { ...(body as Record<string, unknown>), [FP]: fp } : body;
  return { text: JSON.stringify(wire), fp };
}

/** The fingerprint a peer claimed, if this payload has one. */
export function claimedFingerprint(data: unknown): string {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return '';
  const fp = (data as Record<string, unknown>)[FP];
  return typeof fp === 'string' ? fp : '';
}

export interface ChangeSize {
  added: number;
  removed: number;
  changed: number;
}

const isIdList = (v: unknown): v is { id: string }[] =>
  Array.isArray(v) && v.every((x) => !!x && typeof x === 'object' && typeof (x as { id?: unknown }).id === 'string');

/** How much two documents differ. A removed row counts on its own: one delete is already a large change. */
export function changeSize(before: unknown, after: unknown): ChangeSize {
  const b = before && typeof before === 'object' ? (before as Record<string, unknown>) : {};
  const a = after && typeof after === 'object' ? (after as Record<string, unknown>) : {};
  let added = 0;
  let removed = 0;
  let changed = 0;
  for (const k of new Set([...Object.keys(b), ...Object.keys(a)])) {
    if (k === FP) continue;
    if (isIdList(b[k]) || isIdList(a[k])) {
      const bm = new Map((isIdList(b[k]) ? b[k] : []).map((x) => [x.id, x]));
      const am = new Map((isIdList(a[k]) ? a[k] : []).map((x) => [x.id, x]));
      for (const id of am.keys()) if (!bm.has(id)) added++;
      for (const id of bm.keys()) if (!am.has(id)) removed++;
      for (const [id, row] of am) if (bm.has(id) && !same(bm.get(id), row)) changed++;
    } else if (!same(b[k], a[k])) changed++;
  }
  return { added, removed, changed };
}

/** A sync big enough to keep an undo snapshot: any removal, or several adds and edits. */
export function isLargeChange(before: unknown, after: unknown): boolean {
  const c = changeSize(before, after);
  return c.removed > 0 || c.added + c.changed >= 4;
}

type Rec = Record<string, unknown> & { id: string; _fuwa?: { del?: unknown; rev?: unknown; was?: unknown; alt?: unknown } };

function hasClocks(v: unknown): boolean {
  if (Array.isArray(v)) return v.some(hasClocks);
  if (v && typeof v === 'object') {
    const o = v as Record<string, unknown>;
    if (o._fuwa) return true;
    return Object.values(o).some(hasClocks);
  }
  return false;
}

function listKeys(a: Record<string, unknown>, b: Record<string, unknown>): string[] {
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  return [...keys].filter((k) => isIdList(a[k]) || isIdList(b[k]));
}

/**
 * The document as it was before the sync, stamped so it wins the next merge against the synced copy.
 * Data with no version vector is returned as it was: the shared base is already the synced copy, so the
 * restored rows count as this device's newer edits.
 */
export function undoDocument<T>(current: T, snapshot: T, clock: Clock = emptyClock(), device = 'undo'): { doc: T; clock: Clock } {
  if (!hasClocks(current) && !hasClocks(snapshot)) return { doc: structuredClone(snapshot), clock };
  const cur = (current ?? {}) as Record<string, unknown>;
  const snap = structuredClone(snapshot ?? {}) as Record<string, unknown>;
  let c = clock;
  for (const key of listKeys(cur, snap)) {
    const now = new Map((isIdList(cur[key]) ? (cur[key] as Rec[]) : []).map((x) => [x.id, x]));
    const was = new Map((isIdList(snap[key]) ? (snap[key] as Rec[]) : []).map((x) => [x.id, structuredClone(x) as Rec]));
    const out: Rec[] = [];
    for (const [id, row] of was) {
      const live = now.get(id);
      let rec = row;
      if (live?._fuwa) rec = { ...rec, _fuwa: { ...live._fuwa, ...rec._fuwa, del: (live._fuwa as { del?: unknown }).del } };
      const patch: Record<string, unknown> = {};
      for (const f of new Set([...Object.keys(row), ...Object.keys(live ?? {})])) {
        if (f === 'id' || f === 'mod' || f === '_fuwa') continue;
        if (!live || !same(live[f], row[f])) patch[f] = row[f];
      }
      if (!live || Object.keys(patch).length) {
        const next = touch(rec, Object.keys(patch).length ? patch : { id: row.id }, c, device);
        c = next.clock;
        rec = next.record as Rec;
      }
      out.push(rec);
    }
    for (const [id, live] of now) {
      if (was.has(id)) continue;
      const gone = bury(live, c, device);
      c = gone.clock;
      out.push(gone.record as Rec);
    }
    snap[key] = out;
  }
  return { doc: snap as T, clock: c };
}

export interface SyncNote {
  at: number;
  peer: string;
  kind: 'mismatch' | 'repair' | 'ok' | 'fail';
  /** A short line for the sync page. No document contents. */
  detail: string;
}

/** A sentence for the sync history. It names the outcome, never the document. */
export function explainFailure(message: string): string {
  const m = message.toLowerCase();
  if (m.startsWith('version') || m.includes('needs an update') || m.includes('update')) return 'This device needs an update before it can sync.';
  if (m.includes('pair') || m.includes("doesn't know") || m.includes('does not know')) return 'Pair again. This device is no longer trusted.';
  if (m.includes('wi-fi') || m.includes('wifi') || m.includes('reach') || m.includes('network') || m.includes('connect') || m.includes('timed out')) {
    return 'Different Wi-Fi, or the other app is closed.';
  }
  const line = message.replace(/\s+/g, ' ').trim();
  return line.slice(0, 160) || "The sync didn't finish.";
}

const notesKey = (app: string) => `fuwa-sync-log:${app}`;

/** A mismatch or a repair, kept on this device for the sync history. Not synced, not uploaded. */
export function rememberSync(app: string, note: SyncNote): void {
  const all = readNotes(app);
  all.push(note);
  try {
    localStorage.setItem(notesKey(app), JSON.stringify(all.slice(-40)));
  } catch {
    /* the note is still on screen for this run */
  }
}

export function readNotes(app: string): SyncNote[] {
  try {
    const raw = localStorage.getItem(notesKey(app));
    const parsed = raw ? (JSON.parse(raw) as SyncNote[]) : [];
    return Array.isArray(parsed) ? parsed.filter((n) => n && typeof n.at === 'number' && typeof n.detail === 'string') : [];
  } catch {
    return [];
  }
}

const KINDS = new Set<SyncNote['kind']>(['mismatch', 'repair', 'ok', 'fail']);

/** Fold notes the desktop helper wrote into this device's history. A long line is dropped. Not synced. */
export function absorbHistory(app: string, extra: SyncNote[]): SyncNote[] {
  const all = readNotes(app);
  const have = new Set(all.map((n) => `${n.at}\0${n.kind}\0${n.detail}`));
  for (const n of extra) {
    if (!n || typeof n.at !== 'number' || typeof n.detail !== 'string' || typeof n.peer !== 'string') continue;
    if (!KINDS.has(n.kind) || n.detail.length === 0 || n.detail.length > 160) continue;
    const key = `${n.at}\0${n.kind}\0${n.detail}`;
    if (have.has(key)) continue;
    have.add(key);
    all.push({ at: n.at, peer: n.peer.slice(0, 40), kind: n.kind, detail: n.detail });
  }
  const kept = all.slice(-40);
  try {
    localStorage.setItem(notesKey(app), JSON.stringify(kept));
  } catch {
    /* still returned for this run */
  }
  return kept;
}
