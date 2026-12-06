/*
 * The merge from fuwa-core 0.5.0, frozen. Convergence tests use it to show what a single wall-clock
 * `mod` gets wrong. The live merge is `src/merge.ts`.
 *
 * Combining two devices' data (sync), the same way in every Fuwa app. Each device keeps, per paired device, a
 * copy of the data as it stood after their last sync: the "base". Comparing base, this device's data ("mine")
 * and the other device's ("theirs") shows what each side changed since, so both sets of changes are kept:
 *
 * - Lists of things with ids (`spec.lists`) are matched by id. Added on either side: kept. Deleted on one side
 *   and untouched on the other: deleted. Deleted on one side but changed on the other: the change wins, so
 *   nothing someone just worked on disappears.
 * - Inside a matched item, each field is compared the same way, so a title changed on the phone and a colour
 *   changed on the PC both survive.
 * - A field changed on both sides: the item with the newer `mod` (ms) wins; with no `mod`, this device's value.
 * - Other plain objects (settings) are merged field by field; anything else changed on both sides keeps mine.
 *
 * With no base (the first sync, or one side lost it) everything from both sides is kept; an id on both sides
 * keeps the newer copy (by `mod`), or mine.
 *
 * Only one device does the merging (the one that starts the sync) and the other takes the result, so both always
 * end up identical.
 */

export interface MergeSpec {
  /** Top-level keys holding lists of `{ id }` records. */
  lists: readonly string[];
}

type Rec = Record<string, unknown> & { id: string; mod?: number };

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

/** Merge two devices' data. `base` is what both had after their last sync (null: never synced, or lost). */
export function merge3<T extends object>(baseT: T | null, mineT: T, theirsT: T, spec: MergeSpec): T {
  const base = baseT as Record<string, unknown> | null, mine = mineT as Record<string, unknown>, theirs = theirsT as Record<string, unknown>;
  const out: Record<string, unknown> = {};
  for (const k of new Set([...Object.keys(mine), ...Object.keys(theirs)])) {
    if (spec.lists.includes(k)) {
      const asList = (v: unknown) => (Array.isArray(v) ? (v.filter((x) => plain(x) && typeof x.id === 'string') as Rec[]) : []);
      out[k] = mergeList(base ? asList(base[k]) : null, asList(mine[k]), asList(theirs[k]));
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
