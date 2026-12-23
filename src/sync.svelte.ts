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
  syncBackground,
  syncHistory,
  syncSetBackground,
  syncAway,
  syncAwayCollect,
  syncAwayPublish,
  fetchOfficialRelease,
  cacheOfficialRelease,
  launchInstaller,
  installUpdate,
  pcTrayStatus,
  type SyncPeer
} from './native';
import { emptyClock, same, type Clock } from './merge';
import {
  claimedFingerprint,
  absorbHistory,
  explainFailure,
  fingerprint,
  isLargeChange,
  readNotes,
  rememberSync,
  undoDocument,
  withFingerprint,
  withoutFingerprint,
  type SyncNote
} from './syncCheck';
import { buildDelta, canonicalJson, retainUnknown, sha256Text } from './delta';

export interface SyncAdapter<D> {
  /** The app's name, for messages ("Allow Fuwa Plan to install updates…"). */
  appName: string;
  /** Fuwa app slug (`fuwa-plan`). Fallback when `sync_me` does not return `app_id` yet. */
  appSlug?: string;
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
  /** Optional per-peer status under the name on the Sync page (e.g. first-sync waiting). */
  peerStatus?: (peer: SyncPeer) => string | undefined;
}

export interface SyncState {
  peers: SyncPeer[];
  /** The id of the device being synced with right now. */
  busy: string;
  /** The last sync's outcome, for the Sync page. */
  msg: string;
  /** Another device asking to pair, waiting for an answer. */
  ask: { id: string; name: string } | null;
  /** This device's app version, data format, and app slug (for version notices). */
  me: { version: string; format: number; app_id?: string };
  /** What the last sync brought to this device, and from which device. */
  came: { from: string; text: string; at: number } | null;
  /** Phone: "Update from the PC" under way or just done. */
  update: { id: string; got: number; total: number; step: 'copying' | 'allow' | 'error'; msg: string } | null;
  /** "Sync on this Wi-Fi": per device, on unless turned off. */
  auto: boolean;
  /** A large incoming sync can be undone for a few minutes. The snapshot stays on this device. */
  undo: { from: string; text: string; at: number } | null;
  /** The last time this device and a paired one did not end on the same data. */
  check: { from: string; at: number } | null;
  /** Recent syncs, kept on this device. Not part of the synced document. */
  history: SyncNote[];
  /** Background sync. On by default when this computer has paired devices. */
  background: boolean;
  /** Why the background switch could not change, or a short reminder. */
  backgroundNote: string;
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
  const UNDO_MS = 10 * 60 * 1000;
  const undoKey = `fuwa-sync-undo:${a.appName}`;
  const clockKey = `fuwa-sync-clock:${a.appName}`;
  function loadClock(): Clock {
    try {
      const raw = localStorage.getItem(clockKey);
      const v = raw ? (JSON.parse(raw) as Clock).v : null;
      if (v && typeof v === 'object') return { v };
    } catch {
      /* a fresh clock; the next edit is still ordered after what this device stamps */
    }
    return emptyClock();
  }
  function saveClock(c: Clock): void {
    try {
      localStorage.setItem(clockKey, JSON.stringify(c));
    } catch {
      /* kept for this run */
    }
  }
  let clock = loadClock();
  function deviceId(): string {
    const key = `fuwa-sync-device:${a.appName}`;
    try {
      const had = localStorage.getItem(key);
      if (had) return had;
      const id = crypto.randomUUID?.().slice(0, 8) || Math.random().toString(36).slice(2, 10);
      localStorage.setItem(key, id);
      return id;
    } catch {
      return 'device';
    }
  }
  function readUndo(): SyncState['undo'] {
    try {
      const raw = localStorage.getItem(undoKey);
      if (!raw) return null;
      const saved = JSON.parse(raw) as { from: string; text: string; at: number; until: number; data: unknown };
      if (!saved.until || saved.until < Date.now()) {
        localStorage.removeItem(undoKey);
        return null;
      }
      return { from: saved.from, text: saved.text, at: saved.at };
    } catch {
      return null;
    }
  }
  const sync: SyncState = $state({ peers: [], busy: '', msg: '', ask: null, me: { version: '', format: 1 }, came: null, update: null, auto: readAuto(), undo: readUndo(), check: null, history: readNotes(a.appName), background: false, backgroundNote: '' });

  async function loadBackground(): Promise<void> {
    sync.background = await syncBackground();
    const extra = await syncHistory();
    if (extra.length) sync.history = absorbHistory(a.appName, extra);
  }

  async function setBackground(on: boolean): Promise<void> {
    const result = await syncSetBackground(on);
    if (result === 'missing') {
      sync.background = false;
      sync.backgroundNote = 'This app has not added background sync yet.';
      return;
    }
    sync.background = on;
    sync.backgroundNote = on ? 'Only devices you already paired, and only while this one can reach them. No notification.' : '';
  }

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
      if (m) {
        sync.me = { ...m, app_id: m.app_id || a.appSlug };
      }
      meLoaded = !!m;
    } else if (!sync.me.app_id && a.appSlug) {
      sync.me = { ...sync.me, app_id: a.appSlug };
    }
    sync.peers = await syncPeers();
    if (onDesktopApp()) {
      const last = [...sync.peers].sort((x, y) => y.last - x.last)[0];
      if (last?.last) pcTrayStatus(`${last.name} synced at ${new Date(last.last).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`);
    }
  }

  function peerName(id: string): string {
    return sync.peers.find((p) => p.id === id)?.name || 'your other device';
  }

  /** Keep the pre-sync document on this device when the incoming change is large. Not synced. */
  function maybeSnapshot(id: string, before: D, after: D): void {
    if (same(before, after) || !isLargeChange(before, after)) return;
    const from = peerName(id);
    const text = a.describe?.(before, after) || 'A large update';
    const at = Date.now();
    try {
      localStorage.setItem(undoKey, JSON.stringify({ from, text, at, until: at + UNDO_MS, data: before }));
    } catch {
      /* undo lasts for this run only */
    }
    sync.undo = { from, text, at };
  }

  function noteCame(id: string, before: D, after: D): void {
    const text = a.describe?.(before, after) ?? '';
    const line = text || (sync.undo?.at && Date.now() - sync.undo.at < 2000 ? sync.undo.text : '');
    if (!line) return;
    sync.came = { from: peerName(id), text: line, at: Date.now() };
  }

  /** Peers we already re-synced once after a mismatch. A second miss is recorded and left. */
  const retried = new Set<string>();
  function logNote(id: string, kind: SyncNote['kind'], detail: string): void {
    rememberSync(a.appName, { at: Date.now(), peer: peerName(id), kind, detail });
    sync.history = readNotes(a.appName);
  }
  function noteMismatch(id: string): boolean {
    const from = peerName(id);
    const again = !retried.has(id);
    retried.add(id);
    logNote(id, again ? 'repair' : 'mismatch', again ? `Data from ${from} did not match. Syncing again.` : `Data from ${from} still did not match after a second sync.`);
    sync.check = { from, at: Date.now() };
    return again;
  }
  function noteMatch(id: string): void {
    retried.delete(id);
    if (sync.check && sync.check.from === peerName(id)) sync.check = null;
  }

  function reachError(message: string): boolean {
    const m = message.toLowerCase();
    return m.includes('reach') || m.includes('wi-fi') || m.includes('wifi') || m.includes('hotspot') || m.includes('cable') || m.includes('local network');
  }

  async function awayEnabled(): Promise<boolean> {
    if (typeof syncAway !== 'function') return false;
    return (await syncAway().catch(() => ({ on: false, path: '' }))).on;
  }

  function awayPlain(): string {
    return JSON.stringify(withoutFingerprint(a.synced()));
  }

  let awayPublishTimer: ReturnType<typeof setTimeout> | null = null;
  function scheduleAwayPublish(): void {
    if (typeof syncAwayPublish !== 'function') return;
    if (awayPublishTimer) clearTimeout(awayPublishTimer);
    awayPublishTimer = setTimeout(() => void publishAwayQuiet(), 10_000);
  }

  /** Tauri rejects a failed command with the error string itself, not an Error, so read both. */
  function awayErrorText(e: unknown): string {
    if (typeof e === 'string' && e.trim()) return e;
    if (e && typeof e === 'object' && 'message' in e) {
      const m = String((e as { message?: unknown }).message ?? '').trim();
      if (m) return m;
    }
    return 'unknown error';
  }

  async function publishAwayQuiet(): Promise<void> {
    awayPublishTimer = null;
    if (!(await awayEnabled())) return;
    try {
      await syncAwayPublish(awayPlain());
    } catch (e) {
      logNote('folder', 'fail', `Could not update the away folder: ${awayErrorText(e)}`);
    }
  }

  /** Merge other devices' sealed files from the folder. Skips when nothing changed (no save loop). */
  async function mergeAwayFolder(logId: string): Promise<boolean> {
    if (typeof syncAwayCollect !== 'function' || !(await awayEnabled())) return false;
    const parts = await syncAwayCollect().catch(() => [] as { id: string; data: string }[]);
    const before = withoutFingerprint(a.synced());
    let merged = before;
    let used = 0;
    for (const part of parts) {
      try {
        const raw = JSON.parse(part.data) as unknown;
        const theirs = retainUnknown(withoutFingerprint(a.clean(JSON.stringify(withoutFingerprint(raw)))), raw);
        merged = a.merge(null, merged, theirs);
        used += 1;
      } catch {
        /* a file that isn't this app's document */
      }
    }
    if (!used || same(before, merged)) return false;
    maybeSnapshot(logId, before, merged);
    a.apply(merged);
    noteCame(logId, before, merged);
    if (!(await a.saveNow())) throw new Error("Synced, but this device couldn't save. Free up some space.");
    try {
      await syncAwayPublish(JSON.stringify(merged));
    } catch (e) {
      logNote('folder', 'fail', `Could not update the away folder: ${awayErrorText(e)}`);
    }
    logNote(logId, 'ok', `Synced with ${peerName(logId)} from the folder.`);
    return true;
  }

  async function awayFolderTick(): Promise<void> {
    if (sync.busy || !(await awayEnabled())) return;
    try {
      const merged = await mergeAwayFolder('folder');
      if (!merged) await publishAwayQuiet();
    } catch {
      /* folder missing or slow: next tick */
    }
  }

  async function tryAway(id: string): Promise<boolean> {
    try {
      return await mergeAwayFolder(id);
    } catch {
      return false;
    }
  }

  function afterLanSync(): void {
    scheduleAwayPublish();
    void awayFolderTick();
  }

  /** Sync with one paired device. Throws a message fit to show. */
  async function syncWith(id: string, allowTailnet = false): Promise<'done' | 'skip'> {
    if (sync.busy) return 'skip';
    sync.busy = id;
    try {
      try {
      if (!(await a.saveNow())) throw new Error("This device couldn't save, so it didn't sync.");
      let got: { data: string; base: string | null; delta?: boolean; compat?: boolean };
      try {
        got = await syncOpen(id, allowTailnet);
      } catch (e) {
        /* Different data formats: nothing was exchanged. The Sync page shows who should update. */
        if ((e as Error).message.startsWith('VERSION ')) {
          logNote(id, 'fail', explainFailure((e as Error).message));
          sync.msg = '';
          return 'skip';
        }
        if (reachError((e as Error).message) && (await tryAway(id))) {
          sync.msg = '';
          return 'done';
        }
        void publishAwayQuiet();
        throw e;
      }
      const mine = withoutFingerprint(a.synced());
      let merged: D;
      let base: D | null = null;
      try {
        try {
          base = got.base ? retainUnknown(withoutFingerprint(a.clean(got.base)), JSON.parse(got.base)) : null;
        } catch {
          base = null;
        }
        const rawTheirs = JSON.parse(got.data) as unknown;
        merged = a.merge(base, mine, retainUnknown(withoutFingerprint(a.clean(JSON.stringify(withoutFingerprint(rawTheirs)))), rawTheirs));
      } catch {
        syncCancel();
        throw new Error("The other device's data couldn't be read.");
      }
      const wire = await withFingerprint(merged);
      /* A peer that understands deltas gets only the rows that changed since the shared base.
         Anyone else still gets the whole document, exactly as before. */
      let text = wire.text;
      let finishText = wire.text;
      if (got.delta && got.base && base) {
        const delta = buildDelta(base, merged, await sha256Text(got.base), wire.fp);
        text = JSON.stringify(delta);
        finishText = canonicalJson({ ...(merged as object), _fp: wire.fp });
      }
      await syncSend(text);
      /* Anything changed here while the other device was answering (an item ticked off a moment ago) is kept:
         it goes on top of the result, and travels at the next sync like any other change. */
      const now = withoutFingerprint(a.synced());
      const applied = same(now, mine) ? merged : a.merge(mine, now, merged);
      maybeSnapshot(id, mine, applied);
      a.apply(applied);
      if (same(now, mine) && (await fingerprint(applied)) !== wire.fp) noteMismatch(id);
      else noteMatch(id);
      noteCame(id, mine, applied);
      if (!(await a.saveNow())) throw new Error("Synced, but this device couldn't save. Free up some space.");
      await syncFinish(finishText, []);
      sync.msg = '';
      logNote(id, 'ok', `Synced with ${peerName(id)}.`);
      afterLanSync();
      return 'done';
      } catch (e) {
        const message = e instanceof Error ? e.message : "The sync didn't finish.";
        logNote(id, 'fail', explainFailure(message));
        throw e instanceof Error ? e : new Error(message);
      }
    } finally {
      sync.busy = '';
      await refreshPeers();
      void awayFolderTick();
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
    await awayFolderTick();
  }

  /** Debounced publish and a quiet folder pass while the app is open (phone and desktop). */
  function startAwayFolderMaintenance(): () => void {
    const visible = () => typeof document === 'undefined' || document.visibilityState === 'visible';
    const stopAwaySave = a.onChange(() => scheduleAwayPublish());
    const everyAway = setInterval(() => visible() && void awayFolderTick(), 3 * 60_000);
    const soonAway = setTimeout(() => void awayFolderTick(), 1500);
    return () => {
      clearInterval(everyAway);
      clearTimeout(soonAway);
      stopAwaySave();
      if (awayPublishTimer) clearTimeout(awayPublishTimer);
    };
  }

  /** Phone, while the app is open: sync every few minutes, and about 20 seconds after a change. Desktop only keeps the away folder current. */
  function startAutoSync(): () => void {
    if (!canSync()) return () => {};
    const stopAway = startAwayFolderMaintenance();
    if (onDesktopApp()) return stopAway;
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
    setTimeout(() => void autoSyncNow(), 1500);
    return () => {
      stopAway();
      clearInterval(every);
      if (soon) clearTimeout(soon);
      stopHook();
    };
  }

  /** The device this one is answering right now ('' when none). */
  let hosting = '';
  /** A peer to sync with again once this answer finishes, after a fingerprint mismatch. */
  let pendingRepair = '';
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
          const raw = JSON.parse(p.data) as unknown;
          const claimed = claimedFingerprint(raw);
          const before = withoutFingerprint(a.synced());
          const body = withoutFingerprint(raw);
          const after = retainUnknown(withoutFingerprint(a.clean(JSON.stringify(body))), body);
          const retry = !!claimed && (await fingerprint(after)) !== claimed;
          /* Changes made here since this device sent its data are kept on top of the result. */
          const applied = sent && !same(before, sent) ? a.merge(sent, before, after) : after;
          maybeSnapshot(String(p.id), before, applied);
          a.apply(applied);
          sent = null;
          if (retry && noteMismatch(String(p.id))) pendingRepair = String(p.id);
          else if (!retry) noteMatch(String(p.id));
          noteCame(String(p.id), before, applied);
          const saved = await a.saveNow();
          if (saved && !retry) logNote(String(p.id), 'ok', `Synced with ${peerName(String(p.id))}.`);
          if (saved) afterLanSync();
          syncReply('merged', saved ? 'ok' : '');
        } catch {
          logNote(String(p.id), 'fail', "The sync didn't finish.");
          syncReply('merged', '');
        }
      }),
      onSyncEvent<{ id: string }>('done', async (p) => {
        const again = pendingRepair === String(p.id) ? pendingRepair : '';
        pendingRepair = '';
        if (hosting === String(p.id)) {
          hosting = '';
          sync.busy = '';
        }
        await refreshPeers();
        if (again) void syncWith(again);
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

  /** Put back the document from before the last large sync. The snapshot never leaves this device. */
  async function undoSync(): Promise<void> {
    let saved: { data: D; until: number } | null = null;
    try {
      const raw = localStorage.getItem(undoKey);
      saved = raw ? (JSON.parse(raw) as { data: D; until: number }) : null;
    } catch {
      saved = null;
    }
    if (!saved || saved.until < Date.now()) {
      sync.undo = null;
      try {
        localStorage.removeItem(undoKey);
      } catch {
        /* already gone */
      }
      return;
    }
    const restored = undoDocument(a.synced(), saved.data, clock, deviceId());
    clock = restored.clock;
    saveClock(clock);
    a.apply(restored.doc);
    const from = sync.undo?.from || 'that device';
    sync.undo = null;
    try {
      localStorage.removeItem(undoKey);
    } catch {
      /* the document is already back */
    }
    sync.came = { from, text: 'Undone', at: Date.now() };
    await a.saveNow();
  }

  return {
    appName: a.appName,
    sync,
    setAuto,
    loadBackground,
    setBackground,
    refreshPeers,
    syncWith,
    undoSync,
    notes: (): SyncNote[] => readNotes(a.appName),
    autoSyncNow,
    startAutoSync,
    startSyncHost,
    answerPair,
    updateFromPc,
    updateFromPhone,
    downloadRelease,
    saveInstallerForPc,
    versionState: (p: SyncPeer) => versionState(p, sync.me),
    peerStatus: a.peerStatus,
    scheduleAwayPublish,
    publishAwayNow: publishAwayQuiet,
    awayFolderTick,
    mergeAwayFromFolder: mergeAwayFolder
  };
}

export type Sync = ReturnType<typeof createSync>;
