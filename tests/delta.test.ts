import { describe, expect, it } from 'vitest';
import { buildDelta, canonicalJson, expandDelta, retainUnknown } from '../src/delta';
import { emptyClock, merge3, same, touch } from '../src/merge';
import { fingerprint } from '../src/syncCheck';

const spec = { lists: ['items'] };
type Doc = { items: { id: string; title?: string; color?: string; mod?: number; extra?: string }[]; note?: string };

describe('delta', () => {
  it('uses the same canonical text for an object', () => {
    expect(canonicalJson({ n: 1, items: [{ title: 'A', id: 'a' }] })).toBe('{"items":[{"id":"a","title":"A"}],"n":1}');
  });

  it('rebuilds the full document, and four devices still converge', async () => {
    const base: Doc = { items: [{ id: 'a', title: 'A', color: 'red', mod: 1 }], note: 'hi' };
    const edits = ['b', 'c', 'd', 'e'].map((id) => {
      const row = touch({ ...base.items[0] }, id === 'b' ? { title: 'from b' } : { color: id }, emptyClock(), id, 10).record;
      return { items: [row, { id, title: id, mod: 2 }], note: base.note };
    });
    let full: Doc = base;
    for (const doc of edits) full = merge3(base, full, doc, spec);
    const delta = buildDelta(base, full, 'hash', 'fp');
    const back = expandDelta(base, delta);
    delete back._fp;
    expect(same(back, full)).toBe(true);

    let viaDelta: Doc = base;
    for (const doc of [...edits].reverse()) {
      const merged = merge3(base, doc, viaDelta, spec);
      const d = buildDelta(base, merged, 'hash', 'fp');
      const expanded = expandDelta(base, d) as Doc;
      delete (expanded as { _fp?: string })._fp;
      viaDelta = expanded;
    }
    expect(await fingerprint(viaDelta)).toBe(await fingerprint(full));
    expect(same(viaDelta, full)).toBe(true);
  });
});

describe('unknown fields', () => {
  it('puts back a field a cleaner dropped, including on a list row', () => {
    const raw = { items: [{ id: 'a', title: 'A', extra: 'keep' }], theme: 'night' };
    const cleaned = { items: [{ id: 'a', title: 'A' }] };
    expect(retainUnknown(cleaned, raw)).toEqual({ items: [{ id: 'a', title: 'A', extra: 'keep' }], theme: 'night' });
  });
});
