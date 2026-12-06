/*
 * Send only what changed since the last sync with that device, and keep fields a version does not know.
 * A device that does not advertise deltas still gets the whole document. The bytes stay on the encrypted
 * channel between paired devices.
 */
import { same } from './merge';

const SKIP = new Set(['_fp', '_delta', '_base']);

function isObj(v: unknown): v is Record<string, unknown> {
  return !!v && typeof v === 'object' && !Array.isArray(v);
}

function isIdList(v: unknown): v is { id: string }[] {
  return Array.isArray(v) && v.every((x) => isObj(x) && typeof x.id === 'string');
}

/** The same text Rust writes for a delta's expanded document, so both devices store the same base. */
export function canonicalJson(v: unknown): string {
  if (Array.isArray(v)) return '[' + v.map(canonicalJson).join(',') + ']';
  if (isObj(v)) {
    return (
      '{' +
      Object.keys(v)
        .filter((k) => v[k] !== undefined)
        .sort()
        .map((k) => JSON.stringify(k) + ':' + canonicalJson(v[k]))
        .join(',') +
      '}'
    );
  }
  return JSON.stringify(v ?? null);
}

export async function sha256Text(text: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

export interface ListDelta {
  put: { id: string }[];
  del: string[];
}

export interface Delta {
  _delta: 1;
  /** SHA-256 of the raw shared base, the same hex Rust already stores. */
  _base: string;
  _fp: string;
  lists: Record<string, ListDelta>;
  fields: Record<string, unknown>;
  drop: string[];
}

/** What changed from `base` to `full`. Empty lists are left out. */
export function buildDelta(base: unknown, full: unknown, baseHash: string, fp: string): Delta {
  const b = isObj(base) ? base : {};
  const f = isObj(full) ? full : {};
  const lists: Record<string, ListDelta> = {};
  const fields: Record<string, unknown> = {};
  const drop: string[] = [];
  for (const k of new Set([...Object.keys(b), ...Object.keys(f)])) {
    if (SKIP.has(k)) continue;
    if (isIdList(b[k]) || isIdList(f[k])) {
      const bm = new Map((isIdList(b[k]) ? b[k] : []).map((x) => [x.id, x]));
      const fm = new Map((isIdList(f[k]) ? f[k] : []).map((x) => [x.id, x]));
      const put = [...fm].filter(([id, row]) => !same(bm.get(id), row)).map(([, row]) => row);
      const del = [...bm.keys()].filter((id) => !fm.has(id));
      if (put.length || del.length) lists[k] = { put, del };
    } else if (!(k in f)) drop.push(k);
    else if (!same(b[k], f[k])) fields[k] = f[k];
  }
  return { _delta: 1, _base: baseHash, _fp: fp, lists, fields, drop };
}

/** The full document a delta describes. The same rules run in Rust when a delta arrives. */
export function expandDelta(base: unknown, delta: Delta): Record<string, unknown> {
  const out: Record<string, unknown> = isObj(base) ? structuredClone(base) : {};
  for (const k of delta.drop) delete out[k];
  for (const [k, spec] of Object.entries(delta.lists)) {
    const cur = isIdList(out[k]) ? out[k] : [];
    const gone = new Set(spec.del);
    const map = new Map(cur.filter((x) => !gone.has(x.id)).map((x) => [x.id, x]));
    for (const row of spec.put) map.set(row.id, row);
    const order = cur.map((x) => x.id).filter((id) => map.has(id));
    for (const row of spec.put) if (!order.includes(row.id)) order.push(row.id);
    out[k] = order.map((id) => map.get(id));
  }
  for (const [k, v] of Object.entries(delta.fields)) out[k] = v;
  if (delta._fp) out._fp = delta._fp;
  return out;
}

/**
 * Put back keys `clean` dropped, matched by id inside lists. Sync bookkeeping (`_fp`, `_delta`, `_base`)
 * is not put back. This is how an older and a newer save can sync without either throwing fields away.
 */
export function retainUnknown<T>(cleaned: T, raw: unknown): T {
  if (!isObj(cleaned) || !isObj(raw)) return cleaned;
  const out: Record<string, unknown> = { ...cleaned };
  for (const k of Object.keys(raw)) {
    if (SKIP.has(k)) continue;
    if (!(k in out)) {
      out[k] = raw[k];
      continue;
    }
    if (isIdList(out[k]) && isIdList(raw[k])) {
      const byId = new Map(raw[k].map((x) => [x.id, x]));
      out[k] = out[k].map((item) => retainUnknown(item, byId.get(item.id) ?? item));
    } else if (isObj(out[k]) && isObj(raw[k])) out[k] = retainUnknown(out[k], raw[k]);
  }
  return out as T;
}
