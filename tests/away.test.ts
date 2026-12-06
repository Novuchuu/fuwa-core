import { describe, expect, it } from 'vitest';
import { alive, bury, emptyClock, merge3, touch, type Clock } from '../src/merge';

type Item = { id: string; title?: string; mod?: number; _fuwa?: unknown };
type Doc = { items: Item[] };

const spec = { lists: ['items'] };

/** What the encrypted folder carries: each device's document, already decrypted for the merge. */
function folderRound(docs: Doc[]): Doc[] {
  return docs.map((mine, i) => {
    let merged = mine;
    docs.forEach((theirs, j) => {
      if (i !== j) merged = merge3(null, merged, theirs, spec);
    });
    return merged;
  });
}

describe('an encrypted folder between more than three devices', () => {
  it('converges conflicting edits and keeps a delete', () => {
    const ids = ['desk', 'phone', 'tablet', 'laptop'];
    const clocks: Clock[] = ids.map(() => emptyClock());
    let docs: Doc[] = ids.map(() => ({ items: [{ id: '1', title: 'seed', mod: 1 }] }));
    ids.forEach((id, i) => {
      const edited = touch(docs[i].items[0], { title: `from ${id}` }, clocks[i], id, 1_000 + i);
      clocks[i] = edited.clock;
      docs[i] = { items: [edited.record] };
    });
    const removed = bury(docs[3].items[0], clocks[3], ids[3], 2_000);
    docs[3] = { items: [removed.record] };

    let stable = '';
    for (let round = 0; round < 4; round++) {
      docs = folderRound(docs);
      const text = JSON.stringify(docs[0]);
      if (docs.every((d) => JSON.stringify(d) === text)) {
        stable = text;
        break;
      }
    }
    expect(stable).not.toBe('');
    for (const doc of docs) expect(JSON.stringify(doc)).toBe(stable);
    /* The laptop deleted its own edit. The other three titles, which that delete never saw, are still here. */
    for (const id of ['desk', 'phone', 'tablet']) expect(stable).toContain(`from ${id}`);
    expect(alive(docs[0].items).map((item) => item.title)).toEqual(['from tablet']);

    const seen = touch(docs[0].items[0], {}, clocks[0], ids[0], 3_000);
    const gone = bury(seen.record, seen.clock, ids[0], 4_000);
    docs[0] = { items: [gone.record] };
    for (let round = 0; round < 4; round++) docs = folderRound(docs);
    const after = JSON.stringify(docs[0]);
    for (const doc of docs) expect(JSON.stringify(doc)).toBe(after);
    expect(alive(docs[0].items)).toEqual([]);
  });
});
