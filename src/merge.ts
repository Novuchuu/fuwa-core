/*
 * Combining two devices' data (sync), the same way in every Fuwa app. Each device keeps, per paired device, a
 * copy of the data as it stood after their last sync: the "base". Comparing base, this device's data ("mine")
 * and the other device's ("theirs") shows what each side changed since, so both sets of changes are kept.
 *
 * Lists of things with ids (`spec.lists`) are matched by id. Inside a matched item, each field is compared on
 * its own, so a title changed on the phone and a colour changed on the PC both survive.
 *
 * Two ways of deciding a clash, picked per list:
 *
 * - A record with only `mod` (what every app saves today) uses the 0.5.0 rules, unchanged. The newer `mod`
 *   wins a field both sides changed; with no `mod`, this device's value. A delete of something the other side
 *   left untouched stays deleted, and a delete of something the other side changed keeps the change. Saved
 *   files and devices that have not been updated keep syncing.
 * - A record that carries `_fuwa` uses a version vector per device. `touch` stamps the fields an edit really
 *   changed; `bury` leaves a tombstone. A later edit wins because it happened after, not because the clock
 *   said a bigger number, so a clock set to the wrong year cannot pick the winner. A tombstone beats the
 *   version it was deleted from, so the item cannot come back when an older copy syncs. `migrateMod` turns a
 *   saved `mod` into a version a later edit can be ordered after.
 *
 * An app should bump its `SYNC_FORMAT` when it starts keeping `_fuwa`. Until both devices do, a device on the
 * older app drops `_fuwa` in its usual clean and the list still merges the old way.
 *
 * With no base (the first sync, or one side lost it) everything from both sides is kept; an id on both sides
 * keeps the newer copy. Only one device does the merging (the one that starts the sync) and the other takes
 * the result.
 */

export interface MergeSpec {
  /** Top-level keys holding lists of `{ id }` records. */
  lists: readonly string[];
}

/**
 * A version vector. `v` counts edits per device. `_mod` is a `mod` time migrated from older data, and `_gone`
 * marks a delete that was done by removing the row rather than with `bury`. `by` is the device that wrote
 * this stamp ('' when it was migrated). `w` is the wall time in ms, kept so `mod` still moves forward; it is
 * not what picks the winner.
 */
export interface Stamp {
  v: Record<string, number>;
  by: string;
  w: number;
}

/** What this device has already seen. The next `touch` or `bury` is ordered after it. */
export interface Clock {
  v: Record<string, number>;
}

/** Version data on one record. Absent on data saved before this, and on apps that have not adopted it yet. */
export interface FuwaMeta {
  /** The `mod` this row had when it was migrated. */
  was?: Stamp;
  /** Stamps for the fields an edit actually changed. The value sits on the record. */
  rev?: Record<string, Stamp>;
  /**
   * Concurrent values that lost the tie-break. They stay so a later delete of the winner cannot drop an edit
   * the delete never saw.
   */
  alt?: Record<string, { s: Stamp; v: unknown }[]>;
  /** Deletes. A version stays deleted when any of these dominates it. Concurrent deletes are all kept. */
  del?: Stamp[];
}

type Rec = Record<string, unknown> & { id: string; mod?: number; _fuwa?: FuwaMeta };

const plain = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);

/** Equal as data (key order doesn't matter). */
export function same(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((x, i) => same(x, b[i]));
  if (plain(a) && plain(b)) {
    const ka = Object.keys(a).filter((k) => a[k] !== undefined);
    const kb = Object.keys(b).filter((k) => b[k] !== undefined);
    return ka.length === kb.length && ka.every((k) => same(a[k], b[k]));
  }
  return false;
}

export const emptyClock = (): Clock => ({ v: {} });

/** True when every counter in `a` is at least `b`, and one is higher. */
export function dominates(a: Stamp, b: Stamp): boolean {
  const keys = new Set([...Object.keys(a.v), ...Object.keys(b.v)]);
  let strict = false;
  for (const k of keys) {
    const av = a.v[k] ?? 0;
    const bv = b.v[k] ?? 0;
    if (av < bv) return false;
    if (av > bv) strict = true;
  }
  return strict;
}

const realDevice = (s: Stamp) => s.by !== '' && !s.by.startsWith('_');

/** The stamp that wins. A clock is not consulted; a concurrent pair breaks the tie by device id. */
export function laterStamp(a: Stamp, b: Stamp): Stamp {
  if (dominates(a, b)) return a;
  if (dominates(b, a)) return b;
  const ar = realDevice(a);
  const br = realDevice(b);
  if (ar !== br) return ar ? a : b;
  if (a.by !== b.by) return a.by > b.by ? a : b;
  if (a.w !== b.w) return a.w > b.w ? a : b;
  return a;
}

/** Fold a stamp this device has now seen into its clock. */
export function seen(clock: Clock, stamp: Stamp): Clock {
  const v = { ...clock.v };
  for (const [k, n] of Object.entries(stamp.v)) v[k] = Math.max(v[k] ?? 0, n);
  return { v };
}

/** The next edit on `device`. Ordered after everything `clock` has seen, whatever the wall clock says. */
export function tick(clock: Clock, device: string, wall = Date.now()): { clock: Clock; stamp: Stamp } {
  if (!device || device.startsWith('_')) throw new Error('A device id must not be empty or start with _.');
  const v = { ...clock.v, [device]: (clock.v[device] ?? 0) + 1 };
  return { clock: { v }, stamp: { v, by: device, w: wall } };
}

function itemStamp(rec: Rec): Stamp {
  if (rec._fuwa?.was) return rec._fuwa.was;
  /* `mod` is also the wall time of the last `touch`. The version is the `_mod` the edits already carry,
     not that wall time, so a clock set ahead cannot leak into the vector. */
  const revs = Object.values(rec._fuwa?.rev ?? {});
  let carried = -1;
  for (const s of revs) if (typeof s.v._mod === 'number') carried = Math.max(carried, s.v._mod);
  if (carried >= 0) return { v: { _mod: carried }, w: carried, by: '' };
  const mod = typeof rec.mod === 'number' && Number.isFinite(rec.mod) ? rec.mod : 0;
  return { v: { _mod: mod }, w: mod, by: '' };
}

function seenRecord(clock: Clock, rec: Rec): Clock {
  let c = seen(clock, itemStamp(rec));
  const f = rec._fuwa;
  if (!f) return c;
  if (f.was) c = seen(c, f.was);
  for (const s of f.del ?? []) c = seen(c, s);
  for (const s of Object.values(f.rev ?? {})) c = seen(c, s);
  for (const group of Object.values(f.alt ?? {})) for (const a of group) c = seen(c, a.s);
  return c;
}

/**
 * Write `patch` onto a record and stamp those fields. The new stamp is after this record and after `clock`,
 * so it beats a `mod` from a clock set years ahead, and it loses to an edit that was made after it.
 */
export function touch<T extends { id: string }>(
  record: T,
  patch: Record<string, unknown>,
  clock: Clock,
  device: string,
  wall = Date.now()
): { record: T; clock: Clock } {
  const rec = record as T & Rec;
  const was = rec._fuwa?.was ?? itemStamp(rec);
  const stepped = tick(seenRecord(clock, rec), device, wall);
  const rev = { ...(rec._fuwa?.rev ?? {}) };
  for (const f of Object.keys(patch)) {
    if (f === 'id' || f === 'mod' || f === '_fuwa') continue;
    rev[f] = stepped.stamp;
  }
  const alt = { ...(rec._fuwa?.alt ?? {}) };
  for (const f of Object.keys(patch)) delete alt[f];
  const _fuwa: FuwaMeta = { ...rec._fuwa, was, rev, ...(Object.keys(alt).length ? { alt } : {}) };
  if (!Object.keys(alt).length) delete _fuwa.alt;
  const next = { ...structuredClone(rec), ...structuredClone(patch), mod: wall, _fuwa };
  return { record: next as T, clock: stepped.clock };
}

/** Delete a record. The tombstone stays in the list so a later sync cannot bring the row back. */
export function bury<T extends { id: string }>(record: T, clock: Clock, device: string, wall = Date.now()): { record: T; clock: Clock } {
  const rec = record as T & Rec;
  const was = rec._fuwa?.was ?? itemStamp(rec);
  const stepped = tick(seenRecord(clock, rec), device, wall);
  const _fuwa: FuwaMeta = { ...rec._fuwa, was, del: joinDels(rec._fuwa?.del ?? [], [stepped.stamp]) };
  const next = { id: rec.id, mod: wall, _fuwa } as unknown as T;
  return { record: next, clock: stepped.clock };
}

/** True when a tombstone has beaten every version of this row. */
export function isGone(record: { id: string; _fuwa?: FuwaMeta } & Record<string, unknown>): boolean {
  const rec = record as Rec;
  const dels = rec._fuwa?.del ?? [];
  if (!dels.length) return false;
  const stamps: Stamp[] = [];
  if (rec._fuwa?.rev) stamps.push(...Object.values(rec._fuwa.rev));
  for (const group of Object.values(rec._fuwa?.alt ?? {})) for (const a of group) stamps.push(a.s);
  if (rec._fuwa?.was) stamps.push(rec._fuwa.was);
  const hasBody = Object.keys(rec).some((k) => k !== 'id' && k !== 'mod' && k !== '_fuwa');
  if (hasBody && stamps.length === 0) stamps.push(itemStamp(rec));
  if (stamps.length === 0) return true;
  return stamps.every((s) => dels.some((d) => dominates(d, s)));
}

/** The list as a person would see it: tombstones dropped. */
export function alive<T extends { id: string }>(list: readonly T[]): T[] {
  return list.filter((x) => !isGone(x as Rec));
}

/** Remember every stamp in a synced document, so the next local edit is ordered after this sync. */
export function observe(clock: Clock, doc: unknown, spec: MergeSpec): Clock {
  let c = clock;
  if (!plain(doc)) return c;
  for (const k of spec.lists) {
    const list = doc[k];
    if (!Array.isArray(list)) continue;
    for (const item of list) {
      if (plain(item) && typeof item.id === 'string') c = seenRecord(c, item as Rec);
    }
  }
  return c;
}

/**
 * Give each list row a version for the `mod` it already has, when it has none. Safe to call again.
 * Apps that keep `_fuwa` call this on load. Apps that strip unknown fields leave the data as it was.
 */
export function migrateMod<T extends object>(doc: T, spec: MergeSpec): T {
  const out = structuredClone(doc) as Record<string, unknown>;
  for (const k of spec.lists) {
    const list = out[k];
    if (!Array.isArray(list)) continue;
    out[k] = list.map((item) => {
      if (!plain(item) || typeof item.id !== 'string') return item;
      const rec = item as Rec;
      if (rec._fuwa?.was || rec._fuwa?.rev || rec._fuwa?.del) return item;
      const mod = typeof rec.mod === 'number' && Number.isFinite(rec.mod) ? rec.mod : 0;
      const _fuwa: FuwaMeta = { was: { v: { _mod: mod }, w: mod, by: '' } };
      return { ...rec, _fuwa };
    });
  }
  return out as T;
}

/* ---------- the 0.5.0 merge, for data that has no version vector ---------- */

/** One value, three ways. `mineWins`: who wins when both changed it. */
function pick(base: unknown, mine: unknown, theirs: unknown, mineWins: boolean): unknown {
  if (same(mine, theirs)) return mine;
  if (same(mine, base)) return theirs;
  if (same(theirs, base)) return mine;
  if (plain(mine) && plain(theirs)) return mergeObject(plain(base) ? base : {}, mine, theirs, mineWins);
  return mineWins ? mine : theirs;
}

function mergeObject(base: Record<string, unknown>, mine: Record<string, unknown>, theirs: Record<string, unknown>, mineWins: boolean): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const k of new Set([...Object.keys(mine), ...Object.keys(theirs)])) {
    const v = pick(base[k], mine[k], theirs[k], mineWins);
    if (v !== undefined) out[k] = v;
  }
  return out;
}

function mergeItem(base: Rec | undefined, mine: Rec, theirs: Rec): Rec {
  const mineWins = (mine.mod ?? 0) >= (theirs.mod ?? 0);
  if (!base) return structuredClone(mineWins ? mine : theirs);
  const out = mergeObject(base, mine, theirs, mineWins) as Rec;
  out.mod = Math.max(mine.mod ?? 0, theirs.mod ?? 0) || undefined;
  if (out.mod === undefined) delete out.mod;
  return out;
}

export function mergeList(base: Rec[] | null, mine: Rec[], theirs: Rec[]): Rec[] {
  const b = new Map((base ?? []).map((x) => [x.id, x]));
  const m = new Map(mine.map((x) => [x.id, x]));
  const t = new Map(theirs.map((x) => [x.id, x]));
  const out: Rec[] = [];
  const keep = (id: string): Rec | null => {
    const bm = b.get(id), mm = m.get(id), tm = t.get(id);
    if (mm && tm) return mergeItem(bm, mm, tm);
    const only = mm ?? tm;
    if (!only) return null;
    /* On one side only: new there, or deleted on the other. Deleted and untouched since: gone. */
    if (base && bm) return same(only, bm) ? null : structuredClone(only);
    return structuredClone(only);
  };
  for (const x of mine) {
    const r = keep(x.id);
    if (r) out.push(r);
  }
  for (const x of theirs) {
    if (m.has(x.id)) continue;
    const r = keep(x.id);
    if (r) out.push(r);
  }
  return out;
}

/* ---------- version vectors ---------- */

function stableString(v: unknown): string {
  if (Array.isArray(v)) return '[' + v.map(stableString).join(',') + ']';
  if (plain(v)) {
    return '{' + Object.keys(v).filter((k) => v[k] !== undefined).sort().map((k) => JSON.stringify(k) + ':' + stableString(v[k])).join(',') + '}';
  }
  return JSON.stringify(v ?? null);
}

function joinStamp(a?: Stamp, b?: Stamp): Stamp | undefined {
  if (!a) return b;
  if (!b) return a;
  return laterStamp(a, b);
}

/** Drop a delete a later delete already covers, so the list does not grow without a reason. */
function joinDels(a: Stamp[], b: Stamp[]): Stamp[] {
  const all = [...a, ...b];
  const kept = all.filter((s, i) => !all.some((o, j) => i !== j && (dominates(o, s) || (j < i && same(o, s)))));
  return kept.sort((x, y) => (stampKey(x) < stampKey(y) ? -1 : stampKey(x) > stampKey(y) ? 1 : 0));
}

function stampKey(s: Stamp): string {
  return s.by + '\0' + stableString(s.v);
}

type Ver = { s: Stamp; v: unknown };

function fieldVersions(rec: Rec, k: string): Ver[] {
  const out: Ver[] = [];
  if (k in rec && rec[k] !== undefined) {
    const s = rec._fuwa?.rev?.[k] ?? rec._fuwa?.was ?? itemStamp(rec);
    out.push({ s, v: rec[k] });
  }
  for (const a of rec._fuwa?.alt?.[k] ?? []) out.push(a);
  return out;
}

/** The visible value is the newest edit a delete has not covered. The other concurrent edits are kept beside it. */
function reduceField(vers: Ver[], dels: Stamp[]): { win?: Ver; alt: Ver[] } {
  const live = vers.filter((x) => !coveredBy(dels, x.s));
  const kept = live.filter((x, i) => !live.some((o, j) => i !== j && (dominates(o.s, x.s) || (j < i && same(o.s, x.s) && same(o.v, x.v)))));
  if (!kept.length) return { alt: [] };
  let win = kept[0];
  for (const o of kept.slice(1)) {
    if (same(win.s.v, o.s.v) && win.s.by === o.s.by) {
      if (stableString(o.v) > stableString(win.v)) win = o;
      continue;
    }
    if (laterStamp(win.s, o.s) === o.s) win = o;
  }
  const alt = kept.filter((x) => x !== win).sort((a, b) => (stampKey(a.s) < stampKey(b.s) ? -1 : stampKey(a.s) > stampKey(b.s) ? 1 : 0));
  return { win, alt };
}

const coveredBy = (dels: Stamp[], stamp: Stamp) => dels.some((d) => dominates(d, stamp));

/** A delete made by dropping the row. It beats the version in `base`, and not an edit that base never saw. */
function goneStamp(rec: Rec): Stamp {
  let v: Record<string, number> = { ...itemStamp(rec).v };
  for (const s of Object.values(rec._fuwa?.rev ?? {})) {
    for (const [k, n] of Object.entries(s.v)) v[k] = Math.max(v[k] ?? 0, n);
  }
  for (const group of Object.values(rec._fuwa?.alt ?? {})) {
    for (const a of group) for (const [k, n] of Object.entries(a.s.v)) v[k] = Math.max(v[k] ?? 0, n);
  }
  for (const d of rec._fuwa?.del ?? []) {
    for (const [k, n] of Object.entries(d.v)) v[k] = Math.max(v[k] ?? 0, n);
  }
  v = { ...v, _gone: (v._gone ?? 0) + 1 };
  return { v, w: rec.mod ?? itemStamp(rec).w, by: '_gone' };
}

function tomb(rec: Rec): Rec {
  const del = joinDels(rec._fuwa?.del ?? [], [goneStamp(rec)]);
  const _fuwa: FuwaMeta = { ...rec._fuwa, del };
  const out: Rec = { id: rec.id, _fuwa };
  if (typeof rec.mod === 'number') out.mod = rec.mod;
  return out;
}

function mergeItemClocked(mine: Rec, theirs: Rec): Rec {
  const keys = new Set([
    ...Object.keys(mine),
    ...Object.keys(theirs),
    ...Object.keys(mine._fuwa?.rev ?? {}),
    ...Object.keys(theirs._fuwa?.rev ?? {}),
    ...Object.keys(mine._fuwa?.alt ?? {}),
    ...Object.keys(theirs._fuwa?.alt ?? {})
  ]);
  const out: Rec = { id: mine.id || theirs.id };
  const rev: Record<string, Stamp> = {};
  const alt: NonNullable<FuwaMeta['alt']> = {};
  const del = joinDels(mine._fuwa?.del ?? [], theirs._fuwa?.del ?? []);
  for (const k of keys) {
    if (k === 'id' || k === 'mod' || k === '_fuwa') continue;
    const reduced = reduceField([...fieldVersions(mine, k), ...fieldVersions(theirs, k)], del);
    if (!reduced.win || reduced.win.v === undefined) continue;
    out[k] = structuredClone(reduced.win.v);
    rev[k] = reduced.win.s;
    if (reduced.alt.length) alt[k] = reduced.alt.map((a) => ({ s: a.s, v: structuredClone(a.v) }));
  }
  const was = joinStamp(mine._fuwa?.was, theirs._fuwa?.was);
  const _fuwa: FuwaMeta = {};
  if (Object.keys(rev).length) _fuwa.rev = rev;
  if (Object.keys(alt).length) _fuwa.alt = alt;
  if (was) _fuwa.was = was;
  if (del.length) _fuwa.del = del;
  if (Object.keys(_fuwa).length) out._fuwa = _fuwa;
  const walls = [mine.mod ?? 0, theirs.mod ?? 0, ...Object.values(rev).map((s) => s.w), ...del.map((d) => d.w), was?.w ?? 0];
  const mod = Math.max(...walls);
  if (mod) out.mod = mod;
  const kept = Object.keys(out).some((k) => k !== 'id' && k !== 'mod' && k !== '_fuwa');
  if (kept) return out;
  const stub: Rec = { id: out.id, _fuwa: { ...(was ? { was } : {}), ...(del.length ? { del } : {}) } };
  if (out.mod) stub.mod = out.mod;
  return stub;
}

function mergeListClocked(base: Rec[] | null, mine: Rec[], theirs: Rec[]): Rec[] {
  const b = new Map((base ?? []).map((x) => [x.id, x]));
  const m = new Map(mine.map((x) => [x.id, x]));
  const t = new Map(theirs.map((x) => [x.id, x]));
  const ids = new Set<string>([...b.keys(), ...m.keys(), ...t.keys()]);
  const out: Rec[] = [];
  for (const id of ids) {
    const bm = b.get(id);
    let mm = m.get(id);
    let tm = t.get(id);
    /* Dropped from a list, with no tombstone: still a delete of the shared version. */
    if (base && bm && !mm && tm) mm = tomb(bm);
    if (base && bm && !tm && mm) tm = tomb(bm);
    if (!mm && !tm) {
      if (bm) out.push(tomb(bm));
      continue;
    }
    if (mm && tm) out.push(mergeItemClocked(mm, tm));
    else out.push(structuredClone((mm ?? tm)!));
  }
  out.sort((a, c) => (a.id < c.id ? -1 : a.id > c.id ? 1 : 0));
  return out;
}

function listClocked(rows: Rec[] | null): boolean {
  return !!rows?.some((x) => x._fuwa);
}

/** Merge two devices' data. `base` is what both had after their last sync (null: never synced, or lost). */
export function merge3<T extends object>(baseT: T | null, mineT: T, theirsT: T, spec: MergeSpec): T {
  const base = baseT as Record<string, unknown> | null, mine = mineT as Record<string, unknown>, theirs = theirsT as Record<string, unknown>;
  const out: Record<string, unknown> = {};
  for (const k of new Set([...Object.keys(mine), ...Object.keys(theirs)])) {
    if (spec.lists.includes(k)) {
      const asList = (v: unknown) => (Array.isArray(v) ? (v.filter((x) => plain(x) && typeof x.id === 'string') as Rec[]) : []);
      const mb = base ? asList(base[k]) : null;
      const mm = asList(mine[k]);
      const tt = asList(theirs[k]);
      out[k] = listClocked(mb) || listClocked(mm) || listClocked(tt) ? mergeListClocked(mb, mm, tt) : mergeList(mb, mm, tt);
    } else if (base) {
      const v = pick(base[k], mine[k], theirs[k], true);
      if (v !== undefined) out[k] = structuredClone(v);
    } else {
      const v = mine[k] !== undefined ? mine[k] : theirs[k];
      if (v !== undefined) out[k] = structuredClone(v);
    }
  }
  return out as T;
}
