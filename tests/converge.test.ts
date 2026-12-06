import { describe, expect, it } from 'vitest';
import { merge3 as legacyMerge } from './legacy-merge';
import { alive, bury, dominates, emptyClock, laterStamp, merge3, observe, same, touch, type Clock, type Stamp } from '../src/merge';

/*
 * Many devices, random edits, and the cases a single wall-clock `mod` gets wrong.
 * The legacy merge is the frozen 0.5.0 function, so these tests keep a record of what it lost.
 */

const spec = { lists: ['items'] as const };
type Field = 'title' | 'color' | 'done';
type Item = { id: string; title?: string; color?: string; done?: number; mod?: number; _fuwa?: { del?: Stamp[]; rev?: Record<string, Stamp>; was?: Stamp; alt?: Record<string, { s: Stamp; v: unknown }[]> } };
type Doc = { items: Item[] };
const fields: Field[] = ['title', 'color', 'done'];

const clone = <T>(v: T): T => structuredClone(v);
const visible = (doc: Doc) =>
  alive(doc.items)
    .map(({ id, title, color, done }) => {
      const row: { id: string; title?: string; color?: string; done?: number } = { id };
      if (title !== undefined) row.title = title;
      if (color !== undefined) row.color = color;
      if (done !== undefined) row.done = done;
      return row;
    })
    .sort((a, b) => (a.id < b.id ? -1 : 1));

describe('what the wall-clock merge lost', () => {
  const row = { id: 'a', title: 'A', color: 'red', mod: 1 };

  it('lets a colour edited later hide a newer title', () => {
    const mid = legacyMerge(
      { items: [row] },
      { items: [{ id: 'a', title: 'B', color: 'red', mod: 10 }] },
      { items: [{ id: 'a', title: 'A', color: 'blue', mod: 30 }] },
      spec
    );
    const legacy = legacyMerge({ items: [row] }, { items: [mid.items[0]] }, { items: [{ id: 'a', title: 'C', color: 'red', mod: 20 }] }, spec);
    expect(legacy.items[0].title).toBe('B');

    const phone = touch({ ...row }, { title: 'B' }, emptyClock(), 'a', 10);
    const tablet = touch({ ...row }, { title: 'C' }, emptyClock(), 'm', 20);
    const pc = touch({ ...row }, { color: 'blue' }, emptyClock(), 'z', 30);
    const joined = merge3({ items: [row] }, { items: [phone.record] }, { items: [pc.record] }, spec);
    const out = merge3({ items: [row] }, joined, { items: [tablet.record] }, spec);
    expect(alive(out.items)[0].title).toBe('C');
    expect(alive(out.items)[0].color).toBe('blue');
  });

  it('lets a clock set to 2099 win a clash it did not see', () => {
    const legacy = legacyMerge(
      null,
      { items: [{ id: 'a', title: 'future', mod: Date.UTC(2099, 0, 1) }] },
      { items: [{ id: 'a', title: 'now', mod: Date.UTC(2026, 0, 1) }] },
      spec
    );
    expect(legacy.items[0].title).toBe('future');

    const future = touch({ ...row }, { title: 'future' }, emptyClock(), 'a', Date.UTC(2099, 0, 1));
    const now = touch({ ...row }, { title: 'now' }, emptyClock(), 'b', Date.UTC(2026, 0, 1));
    const out = merge3(null, { items: [future.record] }, { items: [now.record] }, spec);
    expect(alive(out.items)[0].title).toBe('now');
  });

  it('drops an edit made on a slow clock after the edit had been seen', () => {
    const seen = { id: 'a', title: 'from the fast clock', color: 'red', mod: Date.UTC(2026, 0, 1) };
    const legacy = legacyMerge(null, { items: [{ ...seen, title: 'typed later', mod: 1_000 }] }, { items: [seen] }, spec);
    expect(legacy.items[0].title).toBe('from the fast clock');

    const jumped = touch({ ...row }, { title: 'from the fast clock' }, emptyClock(), 'fast', Date.UTC(2026, 0, 1));
    const held = merge3(null, { items: [{ ...row }] }, { items: [jumped.record] }, spec);
    const later = touch(held.items[0], { title: 'typed later' }, emptyClock(), 'slow', 1_000);
    const out = merge3(null, { items: [later.record] }, { items: [jumped.record] }, spec);
    expect(alive(out.items)[0].title).toBe('typed later');
  });

  it('brings a deleted item back when there is no shared base', () => {
    const legacy = legacyMerge(null, { items: [] }, { items: [row] }, spec);
    expect(legacy.items.map((x) => x.id)).toEqual(['a']);

    const gone = bury({ ...row }, emptyClock(), 'phone', 50);
    const out = merge3(null, { items: [gone.record] }, { items: [{ ...row }] }, spec);
    expect(visible(out)).toEqual([]);
  });
});

type Write = { id: string; field: Field; value: string | number; stamp: Stamp };
type Del = { id: string; stamp: Stamp };
type Dev = { id: string; doc: Doc; clock: Clock; base: Map<string, Doc>; online: boolean };

const wallOf = (id: string) => (id === 'a' ? Date.UTC(2099, 0, 1) : id === 'b' ? Date.UTC(2001, 5, 1) : Date.UTC(2026, 0, 1) + id.charCodeAt(0) * 1000);

function mulberry32(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function devices(n: number, seed: Doc): Dev[] {
  return Array.from({ length: n }, (_, i) => {
    const id = String.fromCharCode(97 + i);
    const dev: Dev = { id, doc: clone(seed), clock: emptyClock(), base: new Map(), online: true };
    for (let j = 0; j < n; j++) if (j !== i) dev.base.set(String.fromCharCode(97 + j), clone(seed));
    return dev;
  });
}

function sync(a: Dev, b: Dev) {
  if (!a.online || !b.online) return;
  const ba = a.base.get(b.id) ?? null;
  const bb = b.base.get(a.id) ?? null;
  const base = ba && bb && same(ba, bb) ? ba : null;
  const merged = merge3(base, a.doc, b.doc, spec);
  a.doc = clone(merged);
  b.doc = clone(merged);
  a.base.set(b.id, clone(merged));
  b.base.set(a.id, clone(merged));
  a.clock = observe(a.clock, merged, spec);
  b.clock = observe(b.clock, merged, spec);
}

function project(initial: Item[], writes: Write[], dels: Del[]) {
  const ids = new Set<string>([...initial.map((i) => i.id), ...writes.map((w) => w.id), ...dels.map((d) => d.id)]);
  const rows: { id: string; title?: string; color?: string; done?: number }[] = [];
  for (const id of [...ids].sort()) {
    const covered = dels.filter((d) => d.id === id).map((d) => d.stamp);
    const winning = new Map<Field, Write>();
    for (const w of writes.filter((w) => w.id === id && !covered.some((d) => dominates(d, w.stamp)))) {
      const had = winning.get(w.field);
      if (!had || laterStamp(had.stamp, w.stamp) === w.stamp) winning.set(w.field, w);
    }
    if (winning.size === 0) continue;
    const row: { id: string; title?: string; color?: string; done?: number } = { id };
    for (const [field, w] of winning) row[field] = w.value as never;
    rows.push(row);
  }
  return rows;
}

function seedWrites(items: Item[]): Write[] {
  const out: Write[] = [];
  for (const item of items) {
    const stamp: Stamp = { v: { _mod: item.mod ?? 0 }, w: item.mod ?? 0, by: '' };
    for (const field of fields) if (item[field] !== undefined) out.push({ id: item.id, field, value: item[field]!, stamp });
  }
  return out;
}

function heal(devs: Dev[], order: (pairs: [number, number][]) => [number, number][]) {
  for (const d of devs) d.online = true;
  const pairs: [number, number][] = [];
  for (let i = 0; i < devs.length; i++) for (let j = i + 1; j < devs.length; j++) pairs.push([i, j]);
  for (let round = 0; round < 8; round++) {
    for (const [i, j] of order(pairs)) sync(devs[i], devs[j]);
  }
}

describe('many devices converge', () => {
  const start: Doc = {
    items: [
      { id: 'a', title: 'A', color: 'red', mod: 1 },
      { id: 'b', title: 'B', color: 'blue', mod: 1 }
    ]
  };

  function run(seed: number, n: number, steps: number, syncDuring: boolean) {
    const rand = mulberry32(seed);
    const pick = <T>(xs: T[]) => xs[Math.floor(rand() * xs.length)];
    const devs = devices(n, start);
    const writes = seedWrites(start.items);
    const dels: Del[] = [];
    let nextId = 0;
    const script: (() => void)[] = [];
    for (let s = 0; s < steps; s++) {
      const kind = rand();
      const dev = pick(devs);
      if (kind < 0.12) {
        script.push(() => {
          dev.online = rand() < 0.5;
        });
      } else if (kind < 0.34) {
        const id = 'n' + (nextId++).toString(36);
        const title = 't' + Math.floor(rand() * 20);
        const color = rand() < 0.5 ? 'red' : 'gold';
        script.push(() => {
          const made = touch({ id, mod: 0 } as Item, { title, color }, dev.clock, dev.id, wallOf(dev.id));
          dev.clock = made.clock;
          dev.doc = { items: [...dev.doc.items.filter((x) => x.id !== id), made.record] };
          writes.push({ id, field: 'title', value: title, stamp: made.record._fuwa!.rev!.title });
          writes.push({ id, field: 'color', value: color, stamp: made.record._fuwa!.rev!.color });
        });
      } else if (kind < 0.5) {
        script.push(() => {
          const live = alive(dev.doc.items);
          if (!live.length) return;
          const id = pick(live).id;
          dev.doc = {
            items: dev.doc.items.map((item) => {
              if (item.id !== id || alive([item]).length === 0) return item;
              const gone = bury(item, dev.clock, dev.id, wallOf(dev.id));
              dev.clock = gone.clock;
              for (const stamp of gone.record._fuwa?.del ?? []) dels.push({ id, stamp });
              return gone.record;
            })
          };
        });
      } else if (syncDuring && kind < 0.7) {
        const other = pick(devs);
        script.push(() => sync(dev, other));
      } else {
        const field = pick(fields);
        const value = field === 'done' ? Math.floor(rand() * 5) : field + Math.floor(rand() * 8);
        script.push(() => {
          const live = alive(dev.doc.items);
          if (!live.length) return;
          const id = pick(live).id;
          dev.doc = {
            items: dev.doc.items.map((item) => {
              if (item.id !== id || alive([item]).length === 0) return item;
              const next = touch(item, { [field]: value }, dev.clock, dev.id, wallOf(dev.id));
              dev.clock = next.clock;
              writes.push({ id, field, value, stamp: next.record._fuwa!.rev![field] });
              return next.record;
            })
          };
        });
      }
    }
    for (const step of script) step();
    return { devs, writes, dels };
  }

  function expectConverged(devs: Dev[], writes: Write[], dels: Del[], seed: number) {
    const want = project(start.items, writes, dels);
    for (const dev of devs) {
      expect(visible(dev.doc), `seed ${seed} device ${dev.id}`).toEqual(want);
    }
    for (let i = 1; i < devs.length; i++) {
      expect(same(devs[0].doc, devs[i].doc), `seed ${seed} full state`).toBe(true);
    }
  }

  it('converges 3 to 6 devices after random edits, deletes, clashes and offline time', () => {
    for (let n = 3; n <= 6; n++) {
      for (let k = 0; k < 8; k++) {
        const seed = n * 1000 + k;
        const { devs, writes, dels } = run(seed, n, 40, true);
        heal(devs, (pairs) => pairs);
        expectConverged(devs, writes, dels, seed);
      }
    }
  });

  it('reaches the same document whichever order the devices sync in', () => {
    for (let k = 0; k < 12; k++) {
      const seed = 5000 + k;
      const n = 3 + (k % 4);
      const first = run(seed, n, 25, false);
      heal(first.devs, (pairs) => pairs);
      const second = run(seed, n, 25, false);
      heal(second.devs, (pairs) => [...pairs].reverse());
      expect(visible(first.devs[0].doc), `seed ${seed}`).toEqual(visible(second.devs[0].doc));
      expect(same(first.devs[0].doc, second.devs[0].doc), `seed ${seed} tombstones`).toBe(true);
      expectConverged(first.devs, first.writes, first.dels, seed);
    }
  });
});
