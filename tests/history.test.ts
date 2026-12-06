import { describe, expect, it } from 'vitest';
import { merge3 } from '../src/merge';
import { absorbHistory, explainFailure, readNotes, rememberSync } from '../src/syncCheck';

type Doc = { items: { id: string; title: string; mod: number }[] };

const spec = { lists: ['items'] };

describe('sync history', () => {
  it('keeps a background-sync note on this device and drops a line that carries a document', () => {
    localStorage.removeItem('fuwa-sync-log:Plan');
    localStorage.removeItem('fuwa-sync-log:Note');
    const notes = absorbHistory('Plan', [
      { at: 2, peer: 'Phone', kind: 'ok', detail: 'Synced with Phone.' },
      { at: 3, peer: 'Phone', kind: 'ok', detail: 'x'.repeat(161) }
    ]);
    expect(notes).toEqual([{ at: 2, peer: 'Phone', kind: 'ok', detail: 'Synced with Phone.' }]);
    expect(readNotes('Plan').some((n) => n.detail.includes('Synced with Phone.'))).toBe(true);
    expect(readNotes('Note')).toEqual([]);
    expect(JSON.stringify(readNotes('Plan'))).not.toContain('title');
  });

  it('explains a failure without copying the document', () => {
    expect(explainFailure('VERSION 2')).toMatch(/update/);
    expect(explainFailure('Could not reach the device')).toMatch(/Wi-Fi/);
    expect(explainFailure("That device doesn't know this one any more. Pair again.")).toMatch(/Pair again/);
    expect(explainFailure('disk full')).toBe('disk full');
  });

  it('keeps notes on each device while four devices with conflicting edits converge', () => {
    const names = ['desk', 'phone', 'tablet', 'laptop'];
    for (const name of names) localStorage.removeItem(`fuwa-sync-log:${name}`);
    names.forEach((name, i) => rememberSync(name, { at: 1, peer: 'other', kind: 'ok', detail: `only ${name} ${i}` }));

    const base: Doc = { items: [{ id: '1', title: 'old', mod: 0 }] };
    const docs: Doc[] = [
      { items: [{ id: '1', title: 'from desk', mod: 1 }] },
      { items: [{ id: '1', title: 'from phone', mod: 4 }] },
      { items: [{ id: '1', title: 'from tablet', mod: 3 }] },
      { items: [{ id: '1', title: 'from laptop', mod: 2 }] }
    ];
    const fold = (list: Doc[]) => list.reduce((acc, doc) => merge3(base, acc, doc, spec));
    const agreed = fold(docs);
    const again = docs.map(() => fold([agreed, agreed, agreed, agreed]));
    const text = JSON.stringify(agreed);
    for (const doc of again) expect(JSON.stringify(doc)).toBe(text);
    expect(agreed.items[0].title).toBe('from phone');
    expect(text).not.toContain('only desk');

    for (const name of names) {
      const notes = readNotes(name);
      expect(notes.some((n) => n.detail.startsWith(`only ${name}`))).toBe(true);
      expect(notes.every((n) => n.detail.includes(name) || n.detail === 'only ' + name)).toBe(true);
      for (const other of names) {
        if (other !== name) expect(notes.some((n) => n.detail.includes(other))).toBe(false);
      }
    }
  });
});
