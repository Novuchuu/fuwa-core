import { describe, expect, it, vi } from 'vitest';

/* The Rust side, stood in for: the other device has one item, and answers a moment after it gets the result. */
const wire = vi.hoisted(() => ({
  sent: '',
  handlers: {} as Record<string, (p: unknown) => unknown>,
  replies: [] as [string, string][],
  during: () => {},
  desktop: false,
  awayOn: false,
  awayPublish: vi.fn(async () => {})
}));
vi.mock('../src/native', () => ({
  canSync: () => true,
  onDesktopApp: () => wire.desktop,
  syncPeers: async () => [],
  syncMe: async () => ({ version: '1.0.0', format: 1 }),
  syncOpen: async () => ({ data: JSON.stringify({ items: [{ id: 'b', title: 'From the PC', mod: 5 }] }), base: null }),
  syncSend: async (text: string) => {
    wire.sent = text;
    wire.during();
  },
  syncFinish: async () => 0,
  syncCancel: () => {},
  syncReply: (what: string, answer: string) => wire.replies.push([what, answer]),
  syncSetName: () => {},
  deviceName: () => 'Phone',
  onSyncEvent: async (name: string, f: (p: unknown) => unknown) => {
    wire.handlers[name] = f;
    return () => {};
  },
  syncGetUpdate: async () => '',
  installUpdate: () => 'ok',
  pcTrayStatus: () => {},
  syncAway: async () => ({ on: wire.awayOn, path: wire.awayOn ? '/away' : '' }),
  syncAwayCollect: async () => [],
  syncAwayPublish: async () => wire.awayPublish()
}));

import { createSync } from '../src/sync.svelte';
import { merge3 } from '../src/merge';

type D = { items: { id: string; title: string; mod: number }[] };

function app() {
  let data: D = { items: [{ id: 'a', title: 'Lab 4', mod: 1 }] };
  const s = createSync<D>({
    appName: 'Test',
    synced: () => structuredClone(data),
    clean: (t) => JSON.parse(t),
    merge: (b, m, t) => merge3(b, m, t, { lists: ['items'] }),
    apply: (d) => (data = structuredClone(d)),
    saveNow: async () => true,
    onChange: () => () => {}
  });
  return { s, get: () => data, set: (d: D) => (data = d) };
}

describe('away folder while the app is open', () => {
  it('on desktop, startAutoSync publishes after a save without LAN auto-sync', async () => {
    wire.desktop = true;
    wire.awayOn = true;
    wire.awayPublish.mockClear();
    let change: () => void = () => {};
    let data: D = { items: [{ id: 'a', title: 'Lab 4', mod: 1 }] };
    const s = createSync<D>({
      appName: 'Test desktop away',
      synced: () => structuredClone(data),
      clean: (t) => JSON.parse(t),
      merge: (b, m, t) => merge3(b, m, t, { lists: ['items'] }),
      apply: (d) => (data = structuredClone(d)),
      saveNow: async () => true,
      onChange: (f) => {
        change = f;
        return () => {
          change = () => {};
        };
      }
    });
    vi.useFakeTimers();
    const stop = s.startAutoSync();
    try {
      await vi.advanceTimersByTimeAsync(1500);
      wire.awayPublish.mockClear();
      data = { items: [{ id: 'a', title: 'Lab 4', mod: 2 }] };
      change();
      await vi.advanceTimersByTimeAsync(10_000);
      expect(wire.awayPublish).toHaveBeenCalledTimes(1);
      wire.awayPublish.mockClear();
      await vi.advanceTimersByTimeAsync(3 * 60_000);
      expect(wire.awayPublish).toHaveBeenCalledTimes(1);
    } finally {
      stop();
      vi.useRealTimers();
      wire.desktop = false;
      wire.awayOn = false;
    }
  });
});

describe('a change made while a sync is under way', () => {
  it('is kept on the device that started the sync', async () => {
    const x = app();
    wire.during = () => x.set({ items: [...x.get().items, { id: 'c', title: 'Typed meanwhile', mod: 9 }] });
    await x.s.syncWith('pc1');
    expect(x.get().items.map((i) => i.id).sort()).toEqual(['a', 'b', 'c']);
    expect(x.s.notes().some((n) => n.kind === 'ok' && n.detail.startsWith('Synced with'))).toBe(true);
    /* The other device got the result without it; it goes over at the next sync. */
    expect(JSON.parse(wire.sent).items.map((i: { id: string }) => i.id).sort()).toEqual(['a', 'b']);
  });

  it('is kept on the device that answered', async () => {
    wire.during = () => {};
    const x = app();
    await x.s.startSyncHost();
    await wire.handlers.begin({ id: 'ph1' });
    x.set({ items: [{ id: 'a', title: 'Lab 4 (renamed here)', mod: 7 }] });
    await wire.handlers.merged({ id: 'ph1', data: JSON.stringify({ items: [{ id: 'a', title: 'Lab 4', mod: 1 }, { id: 'b', title: 'From the phone', mod: 5 }] }) });
    expect(x.get().items).toEqual([
      { id: 'a', title: 'Lab 4 (renamed here)', mod: 7 },
      { id: 'b', title: 'From the phone', mod: 5 }
    ]);
    expect(wire.replies.at(-1)).toEqual(['merged', 'ok']);
  });

  it('keeps an undo when a sync removes something, and undo puts it back', async () => {
    wire.during = () => {};
    const x = app();
    await x.s.startSyncHost();
    await wire.handlers.begin({ id: 'ph1' });
    await wire.handlers.merged({ id: 'ph1', data: JSON.stringify({ items: [] }) });
    expect(x.s.sync.undo?.from).toBe('your other device');
    await x.s.undoSync();
    expect(x.get().items.map((i) => i.id)).toEqual(['a']);
    expect(x.s.sync.undo).toBeNull();
  });

  it('syncs again once when the fingerprint does not match', async () => {
    wire.during = () => {};
    wire.sent = '';
    const x = app();
    await x.s.startSyncHost();
    await wire.handlers.begin({ id: 'ph1' });
    await wire.handlers.merged({ id: 'ph1', data: JSON.stringify({ items: [{ id: 'a', title: 'Lab 4', mod: 1 }], _fp: 'not-the-hash' }) });
    expect(x.s.sync.check?.from).toBe('your other device');
    expect(x.s.notes().some((n) => n.kind === 'repair')).toBe(true);
    await wire.handlers.done({ id: 'ph1' });
    await vi.waitFor(() => expect(wire.sent).not.toBe(''));
    expect(JSON.parse(wire.sent)._fp).toEqual(expect.any(String));
  });
});
