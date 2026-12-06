import { describe, expect, it } from 'vitest';
import { alive, bury, emptyClock, merge3, touch } from '../src/merge';
import { changeSize, fingerprint, isLargeChange, readNotes, rememberSync, undoDocument, withFingerprint, withoutFingerprint } from '../src/syncCheck';

const spec = { lists: ['items'] };
type Item = { id: string; title?: string; color?: string; mod?: number };
type Doc = { items: Item[] };

describe('fingerprint', () => {
  it('is the same when only the key order differs', async () => {
    const a = await fingerprint({ items: [{ id: 'a', title: 'A', color: 'red' }], n: 1 });
    const b = await fingerprint({ n: 1, items: [{ color: 'red', title: 'A', id: 'a' }] });
    expect(a).toBe(b);
    expect(a).toHaveLength(64);
  });

  it('changes when the data changes, and ignores the fingerprint field itself', async () => {
    const one = await fingerprint({ items: [{ id: 'a', title: 'A' }] });
    const two = await fingerprint({ items: [{ id: 'a', title: 'B' }] });
    expect(one).not.toBe(two);
    const packed = await withFingerprint({ items: [{ id: 'a', title: 'A' }] });
    expect(await fingerprint(JSON.parse(packed.text))).toBe(packed.fp);
    expect(withoutFingerprint(JSON.parse(packed.text))).toEqual({ items: [{ id: 'a', title: 'A' }] });
  });

  it('matches on every device after a four-device sync', async () => {
    const start: Doc = { items: [{ id: 'a', title: 'A', color: 'red', mod: 1 }] };
    const edits = ['b', 'c', 'd', 'e'].map((id, i) => touch(structuredClone(start.items[0]), { title: id, color: 'c' + i }, emptyClock(), id, 1000 + i).record);
    let doc: Doc = start;
    for (const row of edits) doc = merge3(start, doc, { items: [row] }, spec);
    const again = edits.reduce<Doc>((acc, row) => merge3(start, { items: [row] }, acc, spec), start);
    expect(await fingerprint(doc)).toBe(await fingerprint(again));
    const broken = { items: doc.items.map((x) => ({ ...x, title: x.title + '!' })) };
    expect(await fingerprint(broken)).not.toBe(await fingerprint(doc));
    const repaired = merge3(null, broken, doc, spec);
    expect(await fingerprint(repaired)).toBe(await fingerprint(merge3(null, doc, repaired, spec)));
  });
});

describe('undo', () => {
  it('treats a removal or several edits as large, and one new row as small', () => {
    const before = { items: [{ id: 'a', title: 'A' }, { id: 'b', title: 'B' }] };
    expect(isLargeChange(before, { items: [{ id: 'a', title: 'A' }] })).toBe(true);
    expect(changeSize(before, { items: [{ id: 'a', title: 'A' }] }).removed).toBe(1);
    expect(isLargeChange(before, { items: [...before.items, { id: 'c', title: 'C' }] })).toBe(false);
    const many = {
      items: ['a', 'b', 'c', 'd'].map((id) => ({ id, title: id + '2' }))
    };
    expect(isLargeChange({ items: many.items.map((x) => ({ ...x, title: x.id })) }, many)).toBe(true);
  });

  it('puts the previous rows back, and they win the next merge', () => {
    const before: Doc = {
      items: [
        { id: 'a', title: 'A', mod: 1 },
        { id: 'b', title: 'B', mod: 1 },
        { id: 'c', title: 'C', mod: 1 },
        { id: 'd', title: 'D', mod: 1 }
      ]
    };
    const after: Doc = { items: [{ id: 'a', title: 'changed', mod: 9 }, { id: 'e', title: 'new', mod: 9 }] };
    const back = undoDocument(after, before);
    expect(back.doc.items.map((x) => x.id).sort()).toEqual(['a', 'b', 'c', 'd']);
    expect(back.doc.items.find((x) => x.id === 'a')?.title).toBe('A');
    const next = merge3(after, back.doc, after, spec);
    expect(next.items.find((x) => x.id === 'a')?.title).toBe('A');
    expect(next.items.map((x) => x.id).sort()).toEqual(['a', 'b', 'c', 'd']);
  });

  it('restores a stamped row over a tombstone', () => {
    const row = { id: 'a', title: 'Keep', color: 'red', mod: 1 };
    const gone = bury(row, emptyClock(), 'phone', 50).record;
    const back = undoDocument({ items: [gone] }, { items: [row] }, emptyClock(), 'phone');
    const next = merge3(null, back.doc, { items: [gone] }, spec);
    expect(alive(next.items).some((x) => x.title === 'Keep')).toBe(true);
  });
});

describe('sync notes', () => {
  it('keeps a mismatch note on this device only', () => {
    localStorage.clear();
    rememberSync('Test', { at: 1, peer: 'Pixel', kind: 'repair', detail: 'Data from Pixel did not match. Syncing again.' });
    expect(readNotes('Test')).toEqual([{ at: 1, peer: 'Pixel', kind: 'repair', detail: 'Data from Pixel did not match. Syncing again.' }]);
    expect(readNotes('Other')).toEqual([]);
  });
});
