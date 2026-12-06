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
  syncGetPcUpdate,
  fetchOfficialRelease,
  cacheOfficialRelease,
  launchInstaller,
  installUpdate,
  pcTrayStatus,
  type SyncPeer
} from './native';
import { same } from './merge';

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

/* Version checks live in versions.ts (plain functions, easy to test); sync code and screens import them from here too. */
export { newerVersion, versionState, newestElsewhere, olderElsewhere, phoneUpdate, type Newest } from './versions';
import { versionState } from './versions';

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
      /* Anything changed here while the other device was answering (an item ticked off a moment ago) is kept:
         it goes on top of the result, and travels at the next sync like any other change. */
      const now = a.synced();
      a.apply(same(now, mine) ? merged : a.merge(mine, now, merged));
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
  /** What this device sent when it was asked for its data (to spot changes made while the other device merged). */
  let sent: D | null = null;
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
        const ok = await a.saveNow();
        sent = ok ? a.synced() : null;
        syncReply('begin', ok ? JSON.stringify(sent) : '');
      }),
      onSyncEvent<{ id: string; data: string }>('merged', async (p) => {
        try {
          const before = a.synced();
          const after = a.clean(p.data);
          /* Changes made here since this device sent its data are kept on top of the result. */
          a.apply(sent && !same(before, sent) ? a.merge(sent, before, after) : after);
          sent = null;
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

  /** PC: copy a checked installer from a paired phone over Wi-Fi, then open it. */
  async function updateFromPhone(id: string): Promise<void> {
    if (sync.update?.step === 'copying') return;
    sync.update = { id, got: 0, total: 0, step: 'copying', msg: '' };
    try {
      const path = await syncGetPcUpdate(id, (got, total) => {
        if (sync.update) Object.assign(sync.update, { got, total });
      });
      await launchInstaller(path);
      sync.update = null;
    } catch (e) {
      sync.update = { id, got: 0, total: 0, step: 'error', msg: (e as Error).message };
    }
  }

  /**
   * PC, and only after the person asks: download that version from GitHub Releases, check the
   * signature, then open the installer.
   */
  async function downloadRelease(version: string): Promise<void> {
    if (sync.update?.step === 'copying') return;
    sync.update = { id: 'release', got: 0, total: 0, step: 'copying', msg: 'Downloading the official release…' };
    try {
      const path = await fetchOfficialRelease(version);
      await launchInstaller(path);
      sync.update = null;
    } catch (e) {
      sync.update = { id: 'release', got: 0, total: 0, step: 'error', msg: (e as Error).message };
    }
  }

  /** Phone: keep this version's Windows installer, so a paired PC can update over Wi-Fi later. */
  async function saveInstallerForPc(): Promise<void> {
    if (sync.update?.step === 'copying') return;
    sync.update = { id: 'cache', got: 0, total: 0, step: 'copying', msg: 'Downloading the official release…' };
    try {
      await cacheOfficialRelease();
      sync.update = null;
      sync.msg = 'Saved. Your computer can update from this phone over Wi-Fi.';
    } catch (e) {
      sync.update = { id: 'cache', got: 0, total: 0, step: 'error', msg: (e as Error).message };
    }
  }

  return {
    appName: a.appName,
    sync,
    setAuto,
    refreshPeers,
    syncWith,
    autoSyncNow,
    startAutoSync,
    startSyncHost,
    answerPair,
    updateFromPc,
    updateFromPhone,
    downloadRelease,
    saveInstallerForPc,
    versionState: (p: SyncPeer) => versionState(p, sync.me)
  };
}

export type Sync = ReturnType<typeof createSync>;
