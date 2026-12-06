import { describe, it, expect } from 'vitest';
import { alive, bury, emptyClock, merge3, migrateMod, same, touch } from '../src/merge';

const spec = { lists: ['items'] };
type D = { items: { id: string; mod?: number; title?: string; color?: string; done?: number }[]; settings?: Record<string, unknown> };
const d = (items: D['items'], settings?: Record<string, unknown>): D => ({ items, ...(settings ? { settings } : {}) });

describe('merge3', () => {
  it('keeps things added on either side', () => {
    const base = d([{ id: 'a', title: 'A' }]);
    const out = merge3(base, d([{ id: 'a', title: 'A' }, { id: 'm', title: 'M' }]), d([{ id: 'a', title: 'A' }, { id: 't', title: 'T' }]), spec);
    expect(out.items.map((x) => x.id)).toEqual(['a', 'm', 't']);
  });

  it('deletes what one side deleted and the other left alone', () => {
    const base = d([{ id: 'a', title: 'A' }, { id: 'b', title: 'B' }]);
    const out = merge3(base, d([{ id: 'a', title: 'A' }]), d([{ id: 'a', title: 'A' }, { id: 'b', title: 'B' }]), spec);
    expect(out.items.map((x) => x.id)).toEqual(['a']);
  });

  it('keeps a change over a delete', () => {
    const base = d([{ id: 'b', title: 'B' }]);
    const out = merge3(base, d([]), d([{ id: 'b', title: 'B2', mod: 5 }]), spec);
    expect(out.items).toEqual([{ id: 'b', title: 'B2', mod: 5 }]);
  });

  it('keeps both sides’ changes to different fields', () => {
    const base = d([{ id: 'a', title: 'A', color: 'pink', mod: 1 }]);
    const out = merge3(base, d([{ id: 'a', title: 'A!', color: 'pink', mod: 2 }]), d([{ id: 'a', title: 'A', color: 'blue', mod: 3 }]), spec);
    expect(out.items[0]).toEqual({ id: 'a', title: 'A!', color: 'blue', mod: 3 });
  });

  it('lets the newer change win when both changed one field', () => {
    const base = d([{ id: 'a', title: 'A', mod: 1 }]);
    expect(merge3(base, d([{ id: 'a', title: 'mine', mod: 2 }]), d([{ id: 'a', title: 'theirs', mod: 3 }]), spec).items[0].title).toBe('theirs');
    expect(merge3(base, d([{ id: 'a', title: 'mine', mod: 4 }]), d([{ id: 'a', title: 'theirs', mod: 3 }]), spec).items[0].title).toBe('mine');
  });

  it('keeps everything from both on a first sync', () => {
    const out = merge3(null, d([{ id: 'a', title: 'A', mod: 1 }, { id: 'x', title: 'X' }]), d([{ id: 'a', title: 'A2', mod: 2 }, { id: 'y', title: 'Y' }]), spec);
    expect(out.items).toEqual([{ id: 'a', title: 'A2', mod: 2 }, { id: 'x', title: 'X' }, { id: 'y', title: 'Y' }]);
  });

  it('merges settings field by field', () => {
    const base = d([], { a: 1, b: 1 });
    const out = merge3(base, d([], { a: 2, b: 1 }), d([], { a: 1, b: 3 }), spec);
    expect(out.settings).toEqual({ a: 2, b: 3 });
  });

  it('a removed field counts as a change', () => {
    const base = d([{ id: 'a', done: 5 }]);
    const out = merge3(base, d([{ id: 'a' }]), d([{ id: 'a', done: 5 }]), spec);
    expect(out.items[0]).toEqual({ id: 'a' });
  });

  it('gives the same result whichever device merges', () => {
    const base = d([{ id: 'a', title: 'A', mod: 1 }]);
    const m = d([{ id: 'a', title: 'A', mod: 1 }, { id: 'n', title: 'N', mod: 2 }]);
    const t = d([{ id: 'a', title: 'B', mod: 3 }]);
    const one = merge3(base, m, t, spec);
    const two = merge3(base, t, m, spec);
    expect(same(new Set(one.items.map((x) => JSON.stringify(x))), new Set(two.items.map((x) => JSON.stringify(x))))).toBe(true);
    expect(one.items.find((x) => x.id === 'a')).toEqual(two.items.find((x) => x.id === 'a'));
  });
});

describe('version vectors', () => {
  const spec = { lists: ['items'] };
  const row = { id: 'a', title: 'A', color: 'red', mod: 1 };

  it('keeps a title and a colour edited on different devices', () => {
    const left = touch({ ...row }, { title: 'B' }, emptyClock(), 'phone', 10);
    const right = touch({ ...row }, { color: 'blue' }, emptyClock(), 'pc', 3_000_000_000_000);
    const out = merge3({ items: [row] }, { items: [left.record] }, { items: [right.record] }, spec);
    expect(alive(out.items).map(({ id, title, color }) => ({ id, title, color }))).toEqual([{ id: 'a', title: 'B', color: 'blue' }]);
  });

  it('does not let a future clock beat an edit that happened after the sync', () => {
    const jumped = touch({ ...row }, { title: 'future' }, emptyClock(), 'fast', Date.UTC(2099, 0, 1));
    const seen = merge3(null, { items: [{ ...row }] }, { items: [jumped.record] }, spec);
    const after = touch(seen.items[0], { title: 'later' }, emptyClock(), 'slow', 1_000);
    const out = merge3(null, { items: [after.record] }, { items: [jumped.record] }, spec);
    expect(alive(out.items)[0].title).toBe('later');
  });

  it('keeps a delete when an older copy syncs with no shared base', () => {
    const gone = bury({ ...row }, emptyClock(), 'phone', 50);
    const out = merge3(null, { items: [gone.record] }, { items: [{ ...row }] }, spec);
    expect(alive(out.items)).toEqual([]);
    expect(out.items.map((x) => x.id)).toEqual(['a']);
  });

  it('migrateMod can run twice and still accepts a later edit', () => {
    const once = migrateMod(d([row]), spec);
    const twice = migrateMod(once, spec);
    expect(same(once, twice)).toBe(true);
    const edited = touch(twice.items[0], { title: 'B' }, emptyClock(), 'phone', 10);
    const out = merge3(twice, { items: [edited.record] }, twice, spec);
    expect(alive(out.items)[0].title).toBe('B');
  });
});
