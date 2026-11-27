/*
 * Running syncs between paired devices, the same in every Fuwa app. The app hands over its data and how to merge
 * it (an adapter); this file does the rest: the phone starts syncs (on open, every few minutes, soon after a
 * change), every device answers the devices that connect to it (so two phones can sync too), pairing questions,
 * version checks, and "Update from the PC".
 *
 *   const sync = createSync({ appName: 'Fuwa Plan', synced, clean, merge, apply, saveNow, onChange });
 *
 * Pass plain data (`$state.snapshot`), never the live state itself.
 */
import {
  canSync,
  onDesktopApp,
  syncPeers,
  syncOpen,
  syncSend,
  syncFinish,
  syncCancel,
  syncReply,
  syncSetName,
  deviceName,
  onSyncEvent,
  syncMe,
  syncGetUpdate,
  installUpdate,
  pcTrayStatus,
  type SyncPeer
} from './native';

export interface SyncAdapter<D> {
  /** The app's name, for messages ("Allow Fuwa Plan to install updates…"). */
  appName: string;
  /** The part of this device's data that syncs, as plain data. */
  synced(): D;
  /** Data from another device (JSON text), checked and cleaned like a backup. Throws if it isn't usable. */
  clean(text: string): D;
  /** Combine: what both had after their last sync (null if never), this device's, the other device's. */
  merge(base: D | null, mine: D, theirs: D): D;
  /** Put the combined data in place (keeping this device's own settings). */
  apply(d: D): void;
  saveNow(): Promise<boolean>;
  onChange(f: () => void): () => void;
  /** A short line about what a sync brought ("2 new items"), or '' for nothing worth saying. */
  describe?(before: D, after: D): string;
}

export interface SyncState {
  peers: SyncPeer[];
  /** The id of the device being synced with right now. */
  busy: string;
  /** The last sync's outcome, for the Sync page. */
  msg: string;
  /** Another device asking to pair, waiting for an answer. */
  ask: { id: string; name: string } | null;
  /** This device's app version and data format. */
  me: { version: string; format: number };
  /** What the last sync brought to this device, and from which device. */
  came: { from: string; text: string; at: number } | null;
  /** Phone: "Update from the PC" under way or just done. */
  update: { id: string; got: number; total: number; step: 'copying' | 'allow' | 'error'; msg: string } | null;
  /** "Sync on this Wi-Fi": per device, on unless turned off. */
  auto: boolean;
}

/** "0.10.2" > "0.9.0". Compares the dotted numbers; anything else counts as 0. */
export function newerVersion(a: string, b: string): boolean {
  const pa = a.split(/[.-]/).map((x) => parseInt(x, 10) || 0);
  const pb = b.split(/[.-]/).map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) > (pb[i] ?? 0);
  }
  return false;
}

/**
 * How another device's version stands against this one's. 'update-me': it has a newer data format, so this
 * device must update to sync. 'update-them': it has an older format and must update. 'newer': same format, a
 * newer app it can hand over. '' when nothing needs saying.
 */
export function versionState(p: SyncPeer, me: { version: string; format: number }): 'update-me' | 'update-them' | 'newer' | '' {
  if (!p.format || !p.version) return '';
  if (p.format > me.format) return 'update-me';
  if (p.format < me.format) return 'update-them';
  if (p.apk && me.version && newerVersion(p.version, me.version)) return 'newer';
  return '';
}

export function createSync<D>(a: SyncAdapter<D>) {
  const AUTO_KEY = `fuwa-sync-auto:${a.appName}`;
  const readAuto = () => {
    try {
      return localStorage.getItem(AUTO_KEY) !== 'off';
    } catch {
      return true;
    }
  };
  const sync: SyncState = $state({ peers: [], busy: '', msg: '', ask: null, me: { version: '', format: 1 }, came: null, update: null, auto: readAuto() });

  function setAuto(on: boolean): void {
    sync.auto = on;
    try {
      localStorage.setItem(AUTO_KEY, on ? 'on' : 'off');
    } catch {
      /* kept for this run only */
    }
  }

  let meLoaded = false;
  async function refreshPeers(): Promise<void> {
    if (!meLoaded) {
      const m = await syncMe();
      if (m) sync.me = m;
      meLoaded = !!m;
    }
    sync.peers = await syncPeers();
    if (onDesktopApp()) {
      const last = [...sync.peers].sort((x, y) => y.last - x.last)[0];
      if (last?.last) pcTrayStatus(`${last.name} synced at ${new Date(last.last).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`);
    }
  }

  function noteCame(id: string, before: D, after: D): void {
    const text = a.describe?.(before, after) ?? '';
    if (!text) return;
    const from = sync.peers.find((p) => p.id === id)?.name || 'your other device';
    sync.came = { from, text, at: Date.now() };
  }

  /** Sync with one paired device. Throws a message fit to show. */
  async function syncWith(id: string): Promise<'done' | 'skip'> {
    if (sync.busy) return 'skip';
    sync.busy = id;
    try {
      if (!(await a.saveNow())) throw new Error("This device couldn't save, so it didn't sync.");
      let got: { data: string; base: string | null };
      try {
        got = await syncOpen(id);
      } catch (e) {
        /* Different data formats: nothing was exchanged. The Sync page shows who should update. */
        if ((e as Error).message.startsWith('VERSION ')) {
          sync.msg = '';
          return 'skip';
        }
        throw e;
      }
      const mine = a.synced();
      let merged: D;
      try {
        let base: D | null = null;
        try {
          base = got.base ? a.clean(got.base) : null;
        } catch {
          base = null;
        }
        merged = a.merge(base, mine, a.clean(got.data));
      } catch {
        syncCancel();
        throw new Error("The other device's data couldn't be read.");
      }
      const text = JSON.stringify(merged);
      await syncSend(text);
      a.apply(merged);
      noteCame(id, mine, merged);
      if (!(await a.saveNow())) throw new Error("Synced, but this device couldn't save. Free up some space.");
      await syncFinish(text, []);
      sync.msg = '';
      return 'done';
    } finally {
      sync.busy = '';
      await refreshPeers();
    }
  }

  let lastAuto = 0;
  /** Quietly sync with every paired device that's reachable. At most every two minutes. */
  async function autoSyncNow(): Promise<void> {
    if (!canSync() || onDesktopApp() || !sync.auto || sync.busy || Date.now() - lastAuto < 120_000) return;
    lastAuto = Date.now();
    await refreshPeers();
    for (const p of sync.peers) {
      const v = versionState(p, sync.me);
      if (v === 'update-me' || v === 'update-them') continue;
      try {
        await syncWith(p.id);
      } catch {
        /* not home, or the other app is closed: next time */
      }
    }
  }

  /** Phone, while the app is open: sync every few minutes, and about 20 seconds after a change. */
  function startAutoSync(): () => void {
    if (!canSync() || onDesktopApp()) return () => {};
    const visible = () => typeof document === 'undefined' || document.visibilityState === 'visible';
    const every = setInterval(() => visible() && autoSyncNow(), 3 * 60_000);
    let soon: ReturnType<typeof setTimeout> | null = null;
    const stopHook = a.onChange(() => {
      if (!sync.auto || !sync.peers.length) return;
      if (soon) clearTimeout(soon);
      soon = setTimeout(() => {
        soon = null;
        if (visible() && !sync.busy && Date.now() - lastAuto > 30_000) {
          lastAuto = 0;
          autoSyncNow();
        }
      }, 20_000);
    });
    setTimeout(() => autoSyncNow(), 1500);
    return () => {
      clearInterval(every);
      if (soon) clearTimeout(soon);
      stopHook();
    };
  }

  /** The device this one is answering right now ('' when none). */
  let hosting = '';
  /** Answer the devices that connect to this one. Returns a function that stops. */
  async function startSyncHost(): Promise<() => void> {
    if (!canSync()) return () => {};
    if (!onDesktopApp()) syncSetName(deviceName());
    await refreshPeers();
    const stops = await Promise.all([
      onSyncEvent<{ id: string; name: string }>('pair', (p) => {
        sync.ask = { id: String(p.id), name: String(p.name) };
      }),
      onSyncEvent<{ id: string }>('begin', async (p) => {
        if (sync.busy) {
          syncReply('begin', '');
          return;
        }
        hosting = String(p.id);
        sync.busy = hosting;
        syncReply('begin', (await a.saveNow()) ? JSON.stringify(a.synced()) : '');
      }),
      onSyncEvent<{ id: string; data: string }>('merged', async (p) => {
        try {
          const before = a.synced();
          const after = a.clean(p.data);
          a.apply(after);
          noteCame(String(p.id), before, after);
          syncReply('merged', (await a.saveNow()) ? 'ok' : '');
        } catch {
          syncReply('merged', '');
        }
      }),
      onSyncEvent<{ id: string }>('done', async (p) => {
        if (hosting === String(p.id)) {
          hosting = '';
          sync.busy = '';
        }
        await refreshPeers();
      })
    ]);
    return () => stops.forEach((f) => f());
  }

  /** The answer to "Pair with <device>?". */
  function answerPair(yes: boolean): void {
    sync.ask = null;
    syncReply('pair', yes ? 'yes' : 'no');
    if (yes) setTimeout(refreshPeers, 500);
  }

  /** Phone: "Update from the PC". Copies the phone app over Wi-Fi, then hands it to Android's installer. */
  async function updateFromPc(id: string): Promise<void> {
    if (sync.update?.step === 'copying') return;
    sync.update = { id, got: 0, total: 0, step: 'copying', msg: '' };
    try {
      const path = await syncGetUpdate(id, (got, total) => {
        if (sync.update) Object.assign(sync.update, { got, total });
      });
      const r = installUpdate(path);
      if (r === 'ok') sync.update = null;
      else if (r === 'allow') sync.update = { id, got: 0, total: 0, step: 'allow', msg: `Allow ${a.appName} to install updates, then come back and tap Update again.` };
      else throw new Error("Android didn't open the update.");
    } catch (e) {
      sync.update = { id, got: 0, total: 0, step: 'error', msg: (e as Error).message };
    }
  }

  return { sync, setAuto, refreshPeers, syncWith, autoSyncNow, startAutoSync, startSyncHost, answerPair, updateFromPc, versionState: (p: SyncPeer) => versionState(p, sync.me) };
}

export type Sync = ReturnType<typeof createSync>;
