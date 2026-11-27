import { describe, it, expect } from 'vitest';
import { merge3, same } from '../src/merge';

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
