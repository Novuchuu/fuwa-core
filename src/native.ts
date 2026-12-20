/*
 * Everything that needs the native app shell (Tauri), shared by the Fuwa apps. In a plain browser (the web
 * version, or `npm run dev`) every function here quietly does nothing, or falls back to the browser.
 *
 * The Rust side of each call lives in the app's own `src-tauri/src/lib.rs` (thin commands) on top of the
 * `fuwa-core` crate (rust/ in this repo): load_state/save_state, save_backup, sync_*.
 */
import { invoke } from '@tauri-apps/api/core';
import { requireLocalNetwork } from './localNetwork';
import type { McpLogEntry, McpPatch, McpStatus } from './mcp';
import type { SyncNote } from './syncCheck';
import { cancel, isPermissionGranted, requestPermission, Schedule, sendNotification } from '@tauri-apps/plugin-notification';
import { notificationFeedback, selectionFeedback } from '@tauri-apps/plugin-haptics';
import { writeText } from '@tauri-apps/plugin-clipboard-manager';

export const inApp = (): boolean => typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
export const onPhone = (): boolean => typeof navigator !== 'undefined' && /Android|iPhone|iPad/i.test(navigator.userAgent);
export const onDesktopApp = (): boolean => inApp() && !onPhone();
export const onWindowsApp = (): boolean => onDesktopApp() && /Windows/i.test(navigator.userAgent);

/* ---------- notifications ---------- */

/** Ask for notification permission if it has not been granted yet. Call from a tap. */
export async function allowNotifications(): Promise<boolean> {
  if (!inApp()) return false;
  try {
    return (await isPermissionGranted()) || (await requestPermission()) === 'granted';
  } catch {
    return false;
  }
}

export async function notificationsAllowed(): Promise<boolean> {
  if (!inApp()) return false;
  try {
    return await isPermissionGranted();
  } catch {
    return false;
  }
}

/** Remove pending notifications by id. */
export async function cancelNotifications(ids: number[]): Promise<void> {
  if (!inApp() || !ids.length) return;
  try {
    await cancel(ids);
  } catch {
    /* nothing was pending */
  }
}

/**
 * Phone: have Android post a notification at `at` (ms), even with the app closed. Desktop apps can't schedule
 * (the plugin would post it at once), so there this does nothing; the app posts while open instead (notifyNow).
 */
export async function scheduleNotification(id: number, at: number, title: string, body: string): Promise<boolean> {
  if (!inApp() || !onPhone() || at <= Date.now() + 1000) return false;
  try {
    if (!(await isPermissionGranted())) return false;
    sendNotification({ id, title, body, schedule: Schedule.at(new Date(at), false, true) });
    return true;
  } catch {
    return false;
  }
}

/** Post a notification right now (desktop, or a phone while the app is open). */
export async function notifyNow(title: string, body: string): Promise<void> {
  if (!inApp()) return;
  try {
    if (await isPermissionGranted()) sendNotification({ title, body });
  } catch {
    /* a convenience only */
  }
}

/* ---------- the app's saved data, as a file (fuwa_core::state) ---------- */

/** The saved data from the app's own data folder; null on a first start. Throws if the file can't be read. */
export async function loadStateFile(): Promise<string | null> {
  const text = await invoke<string | null>('load_state');
  return typeof text === 'string' ? text : null;
}

/** Write the saved data. `room`: space left afterwards in bytes, or null when the device won't say. */
export async function saveStateFile(data: string): Promise<{ ok: boolean; room: number | null }> {
  try {
    const room = await invoke<number | null>('save_state', { data });
    return { ok: true, room: typeof room === 'number' && Number.isFinite(room) ? room : null };
  } catch {
    return { ok: false, room: null };
  }
}

let backupTimer: ReturnType<typeof setTimeout> | undefined;
let lastBackup = 0;
/**
 * Desktop only: keep today's automatic backup file up to date (fuwa_core::backup). Written a few seconds after
 * a change and then at most every ten minutes.
 */
export function pushBackup(build: () => { day: string; data: string }): void {
  if (!onDesktopApp()) return;
  clearTimeout(backupTimer);
  const wait = Math.max(5000, lastBackup + 600_000 - Date.now());
  backupTimer = setTimeout(() => {
    lastBackup = Date.now();
    invoke('save_backup', build()).catch(() => {});
  }, wait);
}

/** Desktop: open the folder with the daily backups. */
export async function openBackups(): Promise<boolean> {
  if (!onDesktopApp()) return false;
  return invoke<boolean>('open_backups').then((x) => x === true, () => false);
}

/**
 * Save a file for the person: the desktop app writes it to Downloads (`save_file`) and returns where; a phone or
 * browser downloads it through the page.
 */
export async function saveFile(name: string, text: string): Promise<string | null> {
  if (onDesktopApp()) {
    try {
      return await invoke<string>('save_file', { name, data: text });
    } catch {
      return null;
    }
  }
  const native = (globalThis as unknown as { FuwaFiles?: { save(name: string, text: string): boolean } }).FuwaFiles;
  if (native) {
    try {
      return native.save(name, text) ? 'Downloads' : null;
    } catch {
      return null;
    }
  }
  try {
    const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
    const a = Object.assign(document.createElement('a'), { href: url, download: name });
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
    return 'Downloads';
  } catch {
    return null;
  }
}

/* ---------- the phone's own buzz and clipboard ---------- */

/** A short double buzz (done, saved). */
export function buzz(): void {
  if (inApp() && onPhone()) {
    notificationFeedback('success').catch(() => {});
    return;
  }
  try {
    navigator.vibrate?.([60, 50, 60]);
  } catch {
    /* no vibration on this device */
  }
}

/** The small tick a hold gives when its menu opens. */
export function tick(): void {
  if (inApp() && onPhone()) {
    selectionFeedback().catch(() => {});
    return;
  }
  try {
    navigator.vibrate?.(12);
  } catch {
    /* ignore */
  }
}

export async function copyText(text: string): Promise<void> {
  if (inApp()) {
    await writeText(text);
    return;
  }
  await navigator.clipboard.writeText(text);
}

/** Open an http(s) link in the device's browser. Only those two kinds of address are ever opened. */
export async function openLink(url: string): Promise<void> {
  if (!/^https?:\/\/[^\s<>"']+$/i.test(url)) return;
  if (inApp()) {
    await invoke('plugin:opener|open_url', { url }).catch(() => {});
    return;
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}

/** Android: hand data to the home-screen widgets (the app's Widgets.kt reads it). */
export function pushWidget(build: () => unknown): void {
  if (!inApp() || !onPhone()) return;
  try {
    invoke('save_widget', { data: JSON.stringify(build()) }).catch(() => {});
  } catch {
    /* no widgets in this shell */
  }
}

/**
 * The first picture is ready: let Android's opening screen go (the app's Launch.kt keeps it up until now, so
 * opening goes straight from it to the app, with no empty screen between).
 */
export function appDrawn(): void {
  const native = (globalThis as unknown as { FuwaLaunch?: { drawn(): void } }).FuwaLaunch;
  try {
    native?.drawn();
  } catch {
    /* an older app shell: its opening screen goes by itself */
  }
}

/** A name for this phone, shown on the other device ("Pair with Pixel 8?"). */
export function deviceName(): string {
  if (typeof navigator === 'undefined') return 'This device';
  const m = /Android [\d.]+; ([^;)]+)/.exec(navigator.userAgent);
  const model = m?.[1]?.replace(/ Build\/.*/, '').trim();
  if (model && model !== 'K') return model.slice(0, 40);
  return onPhone() ? 'Phone' : 'This device';
}

/* ---------- syncing with a paired device over Wi-Fi (fuwa_core::p2p) ---------- */

/**
 * Another device this one is paired with. `last`: last sync (ms), 0 if never. `version` and `format`: its app
 * version and synced-data format when last reached ('' and 0 before that). `apk` (phone): the PC can send the
 * phone app for its version ("Update from the PC").
 */
export interface SyncPeer {
  id: string;
  name: string;
  last: number;
  version: string;
  format: number;
  /** Fuwa app slug last reported by this device (`fuwa-plan`, …). */
  app_id?: string;
  apk: boolean;
  /** Its clock against this device's at the last sync, in seconds (0 when unknown). */
  skew?: number;
  /** The newest version it had heard of on another device, and which device has it ('' when none). */
  best_v?: string;
  best_by?: string;
  /** 'phone' or 'pc' ('' when it hasn't said). */
  kind?: string;
  /** It has a checked Windows installer for its own version ("Update from your phone"). */
  setup?: boolean;
  /** The device that introduced it ('' when it was paired here with a code). */
  via?: string;
}
/** What a device shows while pairing: the QR code picture (SVG), the 6 digits and how long they work. */
export interface PairOffer {
  host: string;
  svg: string;
  code: string;
  seconds: number;
}

export const canSync = (): boolean => inApp();
const msg = (e: unknown, fallback: string) => new Error(typeof e === 'string' ? e : fallback);
const okVersion = (v: unknown) => (/^[0-9A-Za-z.-]{1,24}$/.test(String(v ?? '')) ? String(v) : '');

const okSlug = (v: unknown) => (/^[0-9A-Za-z-]{1,40}$/.test(String(v ?? '')) ? String(v) : '');

export async function syncPeers(): Promise<SyncPeer[]> {
  if (!canSync()) return [];
  try {
    const list = await invoke<SyncPeer[]>('sync_peers');
    return list.map((p) => ({
      id: String(p.id),
      name: String(p.name),
      last: Number(p.last) || 0,
      version: okVersion(p.version),
      format: Number(p.format) || 0,
      app_id: okSlug(p.app_id),
      apk: p.apk === true,
      skew: Number.isFinite(Number(p.skew)) ? Math.trunc(Number(p.skew)) : 0,
      best_v: okVersion(p.best_v),
      best_by: String(p.best_by ?? '').slice(0, 40),
      kind: p.kind === 'phone' || p.kind === 'pc' ? p.kind : '',
      via: String(p.via ?? '').slice(0, 40),
      setup: p.setup === true
    }));
  } catch {
    return [];
  }
}

/** This device's app version and synced-data format (null outside the app). */
export async function syncMe(): Promise<{ version: string; format: number; app_id?: string } | null> {
  if (!canSync()) return null;
  try {
    const m = await invoke<{ version: string; format: number; app_id?: string }>('sync_me');
    const app_id = okSlug(m.app_id);
    return { version: String(m.version), format: Number(m.format) || 1, ...(app_id ? { app_id } : {}) };
  } catch {
    return null;
  }
}

export async function syncForget(id: string): Promise<void> {
  await invoke('sync_forget', { id });
}

/** Drop a lost device so introductions cannot bring it back. `missing` when this app has no command for it yet. */
export async function syncRevoke(id: string): Promise<'ok' | 'missing'> {
  if (!canSync()) return 'missing';
  try {
    await invoke('sync_revoke', { id });
    return 'ok';
  } catch {
    return 'missing';
  }
}

/** Whether background sync is on. Off when the app has not added the command. */
export async function syncBackground(): Promise<boolean> {
  if (!canSync()) return false;
  try {
    return (await invoke<boolean>('sync_background')) === true;
  } catch {
    return false;
  }
}

/** Notes the background helper wrote. Empty when the app has not added the command. */
export async function syncHistory(): Promise<SyncNote[]> {
  if (!canSync()) return [];
  try {
    const list = await invoke<SyncNote[]>('sync_history');
    if (!Array.isArray(list)) return [];
    return list.filter(
      (n) => n && typeof n.at === 'number' && typeof n.detail === 'string' && (n.kind === 'ok' || n.kind === 'fail' || n.kind === 'repair' || n.kind === 'mismatch')
    );
  } catch {
    return [];
  }
}

/** Turn background sync on or off. It stays off when the app has not added the command. */
export async function syncSetBackground(on: boolean): Promise<'ok' | 'missing'> {
  if (!canSync()) return 'missing';
  try {
    await invoke('sync_set_background', { on });
    return 'ok';
  } catch {
    return 'missing';
  }
}

/** Remember a hotspot or USB address. A public address is refused by the native side. */
export async function syncRememberDirect(host: string): Promise<'ok' | 'missing'> {
  if (!canSync()) return 'missing';
  try {
    await invoke('sync_remember_direct', { host });
    return 'ok';
  } catch {
    return 'missing';
  }
}

/** Older app shells don't have this command yet; null means supported but disabled. */
export async function syncTailnetAddress(id: string): Promise<{ address: string | null } | null> {
  if (!canSync()) return null;
  try {
    return { address: await invoke<string | null>('sync_tailnet_address', { id }) };
  } catch {
    return null;
  }
}

export async function syncSetTailnetAddress(id: string, address: string | null): Promise<void> {
  try {
    await invoke('sync_set_tailnet_address', { id, address });
  } catch (e) {
    throw msg(e, "Couldn't save the Tailscale address.");
  }
}

/** Pair at an address the person typed, with the 6-digit code. */
export async function syncPairAt(host: string, code: string): Promise<SyncPeer> {
  await requireLocalNetwork();
  const name = deviceName();
  try {
    return await invoke<SyncPeer>('sync_pair_at', { host, code, name });
  } catch (e) {
    throw msg(e, "Couldn't pair at that address.");
  }
}

declare global {
  interface Window {
    FuwaAway?: { startPick(): void; takeResult(): string };
  }
}

/** Open the system folder picker. Returns a path (desktop) or content tree URI (Android). */
export async function pickAwayFolder(): Promise<string | null> {
  if (!inApp()) return null;
  if (onPhone()) {
    const bridge = window.FuwaAway;
    if (!bridge?.startPick) return null;
    bridge.startPick();
    for (let i = 0; i < 100; i++) {
      await new Promise((r) => setTimeout(r, 200));
      const uri = bridge.takeResult?.() ?? '';
      if (uri) return uri.slice(0, 2000);
    }
    return null;
  }
  try {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ directory: true, multiple: false, title: 'Fuwa folder' });
    if (picked == null) return null;
    const p = Array.isArray(picked) ? picked[0] : picked;
    return typeof p === 'string' ? p.slice(0, 2000) : null;
  } catch {
    try {
      const p = await invoke<string | null>('sync_pick_away_folder');
      return p ? String(p).slice(0, 2000) : null;
    } catch {
      return null;
    }
  }
}

/** Whether an encrypted folder is in use. Off when the app has not added it. */
export async function syncAway(): Promise<{ on: boolean; path: string }> {
  if (!canSync()) return { on: false, path: '' };
  try {
    const r = await invoke<{ on?: boolean; path?: string }>('sync_away');
    return { on: r?.on === true, path: String(r?.path ?? '').slice(0, 300) };
  } catch {
    return { on: false, path: '' };
  }
}

/** Turn the encrypted folder on (pick the shared Fuwa folder root) or off (`null`). */
export async function syncAwaySet(path: string | null): Promise<'ok' | 'missing'> {
  if (!canSync()) return 'missing';
  try {
    await invoke('sync_set_away', { path });
    return 'ok';
  } catch (e) {
    if (path == null) return 'missing';
    throw new Error((e as Error).message || "Couldn't use that folder.");
  }
}

/** Sealed files from other devices in this app's subfolder that this key cannot open. */
export async function syncAwayForeignLocked(): Promise<number> {
  if (!canSync()) return 0;
  try {
    const n = await invoke<number>('sync_away_foreign');
    return typeof n === 'number' && n > 0 ? n : 0;
  } catch {
    return 0;
  }
}

/** Documents other paired devices left in the folder. Empty when the switch is off. */
export async function syncAwayCollect(): Promise<{ id: string; data: string }[]> {
  if (!canSync()) return [];
  try {
    const list = await invoke<{ id: string; data: string }[]>('sync_away_collect');
    if (!Array.isArray(list)) return [];
    return list
      .map((p) => ({ id: String(p.id).slice(0, 40), data: String(p.data ?? '') }))
      .filter((p) => p.data.length > 0 && p.data.length < 8_000_000);
  } catch {
    return [];
  }
}

/** Leave this device's document in the folder, as ciphertext. */
export async function syncAwayPublish(data: string): Promise<void> {
  if (!canSync()) return;
  await invoke('sync_away_publish', { data });
}

/** Passphrase-locked export of the away encryption key (for a device that is not paired yet). */
export async function syncAwayKeyExport(passphrase: string): Promise<{ text: string; qr: string } | null> {
  if (!canSync()) return null;
  try {
    return await invoke<{ text: string; qr: string }>('sync_away_key_export', { passphrase });
  } catch {
    return null;
  }
}

/** Install an exported away key on this device. */
export async function syncAwayKeyImport(passphrase: string, text: string): Promise<'ok' | 'fail'> {
  if (!canSync()) return 'fail';
  try {
    await invoke('sync_away_key_import', { passphrase, text });
    return 'ok';
  } catch {
    return 'fail';
  }
}

/** Keep up to N encrypted backups in the away folder (0 = off). */
export async function syncAwaySnapshots(keep: number): Promise<'ok' | 'missing'> {
  if (!canSync()) return 'missing';
  try {
    await invoke('sync_away_snapshots', { keep: Math.max(0, Math.min(20, keep)) });
    return 'ok';
  } catch {
    return 'missing';
  }
}

/** Start pairing (show a code). Throws a message fit to show. */
export async function syncOffer(): Promise<PairOffer> {
  await requireLocalNetwork();
  try {
    return await invoke<PairOffer>('sync_offer');
  } catch (e) {
    throw msg(e, "Couldn't start pairing.");
  }
}

export function syncOfferCancel(): void {
  if (canSync()) invoke('sync_offer_cancel').catch(() => {});
}

/** Tell the native side what this phone is called, for the devices it pairs and syncs with. */
export function syncSetName(name: string): void {
  if (canSync()) invoke('sync_set_name', { name }).catch(() => {});
}

/** Answer the native side's sync questions ("pair", "begin", "merged"). */
export function syncReply(kind: 'pair' | 'begin' | 'merged', value: string): void {
  invoke('sync_reply', { kind, value }).catch(() => {});
}

/** Be told when another device wants something. Returns a function that stops listening. */
export async function onSyncEvent<T>(name: 'pair' | 'begin' | 'merged' | 'done', f: (p: T) => void): Promise<() => void> {
  const { listen } = await import('@tauri-apps/api/event');
  return listen<T>('fuwa-sync-' + name, (e) => f(e.payload));
}

/** The other device's name from a scanned link, or null if it isn't a pairing link. */
export async function syncReadLink(link: string): Promise<{ name: string; kind?: string } | null> {
  try {
    return await invoke<{ name: string; kind?: string } | null>('sync_read_link', { link });
  } catch {
    return null;
  }
}

/** Pair from a scanned link, or from the 6 digits. Waits for the other device to say yes. */
export async function syncPair(how: { link: string } | { code: string }): Promise<SyncPeer> {
  await requireLocalNetwork();
  const name = deviceName();
  try {
    return 'link' in how ? await invoke<SyncPeer>('sync_pair_link', { link: how.link, name }) : await invoke<SyncPeer>('sync_pair_code', { code: how.code, name });
  } catch (e) {
    throw msg(e, "Couldn't pair.");
  }
}

/** Start a sync. Returns the other device's data and, when both still have it, what they last agreed on. */
export async function syncOpen(id: string, allowTailnet = false): Promise<{ data: string; base: string | null; delta?: boolean; compat?: boolean }> {
  try {
    return await invoke<{ data: string; base: string | null; delta?: boolean; compat?: boolean }>('sync_open', allowTailnet ? { id, allowTailnet } : { id });
  } catch (e) {
    throw msg(e, "Couldn't sync.");
  }
}

export async function syncSend(merged: string): Promise<void> {
  try {
    await invoke('sync_send', { merged });
  } catch (e) {
    throw msg(e, "Couldn't sync.");
  }
}

/** Finish a sync. Returns how many files (pictures, sounds) moved. */
export async function syncFinish(merged: string, wanted: string[] = []): Promise<number> {
  try {
    return await invoke<number>('sync_finish', { merged, wanted });
  } catch (e) {
    throw msg(e, "Syncing didn't finish.");
  }
}

export function syncCancel(): void {
  if (canSync()) invoke('sync_cancel').catch(() => {});
}

/** Phone: copy the phone app from the paired PC ("Update from the PC"). Returns where it was saved. */
export async function syncGetUpdate(id: string, progress: (got: number, total: number) => void): Promise<string> {
  const { listen } = await import('@tauri-apps/api/event');
  const stop = await listen<{ got: number; total: number }>('fuwa-sync-update', (e) => progress(Number(e.payload.got) || 0, Number(e.payload.total) || 0));
  try {
    return await invoke<string>('sync_get_update', { id });
  } catch (e) {
    throw msg(e, "Couldn't get the update from the PC.");
  } finally {
    stop();
  }
}

/** Android: hand the copied update to Android's installer. 'allow': "Install unknown apps" must be allowed first. */
export function installUpdate(path: string): 'ok' | 'allow' | 'failed' {
  const b = (globalThis as unknown as { FuwaUpdate?: { install(p: string): string } }).FuwaUpdate;
  if (!b || typeof b.install !== 'function') return 'failed';
  try {
    const r = b.install(path);
    return r === 'ok' || r === 'allow' ? r : 'failed';
  } catch {
    return 'failed';
  }
}

/** Android: a pairing link the camera opened the app with; picked up once. `scheme` is the app's ("fuwaplan"). */
export function takePairLink(scheme: string): string | null {
  const b = (globalThis as unknown as { FuwaPair?: { take(): string } }).FuwaPair;
  if (!b || typeof b.take !== 'function') return null;
  try {
    const link = b.take();
    return new RegExp(`^${scheme}:\\/\\/pair\\?[A-Za-z0-9=&%._~-]{1,400}$`).test(link) ? link : null;
  } catch {
    return null;
  }
}

/** Phone: "Scan a code" opens the phone's camera app. False when there's no camera app to open. */
export function openCamera(): boolean {
  const b = (globalThis as unknown as { FuwaPair?: { openCamera?(): boolean } }).FuwaPair;
  if (!b || typeof b.openCamera !== 'function') return false;
  try {
    return b.openCamera() === true;
  } catch {
    return false;
  }
}

/** Windows: the tray menu's status line. */
export function pcTrayStatus(text: string): void {
  if (onWindowsApp()) invoke('pc_tray_status', { text }).catch(() => {});
}

/* ---------- updating the PC copy from the project folder (the app's src-tauri/src/update.rs) ---------- */

export interface UpdateInfo {
  available: boolean;
  newer: boolean;
  /** Seconds since 1970. */
  built: number;
  changed: number;
}
/** Only on the PC that has the project folder; null everywhere else. */
export async function updateInfo(): Promise<UpdateInfo | null> {
  if (!onDesktopApp()) return null;
  try {
    const u = await invoke<UpdateInfo>('update_info');
    return u && u.available ? { available: true, newer: !!u.newer, built: Number(u.built) || 0, changed: Number(u.changed) || 0 } : null;
  } catch {
    return null;
  }
}
/** Opens the updater window; the app closes itself so it can be replaced. Resolves false if it could not start. */
export async function updateStart(): Promise<boolean> {
  if (!onDesktopApp()) return false;
  try {
    return !!(await invoke<boolean>('update_start'));
  } catch {
    return false;
  }
}

/* ---------- a newer PC, from a paired phone or from GitHub Releases ---------- */

/**
 * PC: copy the Windows installer a paired phone saved, over Wi-Fi. The Rust side checks the signature
 * and SHA256SUMS before it returns the path. Does not open the installer.
 */
export async function syncGetPcUpdate(id: string, progress: (got: number, total: number) => void): Promise<string> {
  const { listen } = await import('@tauri-apps/api/event');
  const stop = await listen<{ got: number; total: number }>('fuwa-sync-pc-update', (e) => progress(Number(e.payload.got) || 0, Number(e.payload.total) || 0));
  try {
    return await invoke<string>('sync_get_pc_update', { id });
  } catch (e) {
    throw msg(e, "This app doesn't have the update-from-phone command yet.");
  } finally {
    stop();
  }
}

/** Opt-in: download one official release from GitHub Releases, check it, and return where it was saved. */
export async function fetchOfficialRelease(version: string): Promise<string> {
  try {
    return await invoke<string>('update_fetch_release', { version });
  } catch (e) {
    throw msg(e, "Couldn't download the official release.");
  }
}

/** Phone: download this version's Windows installer from GitHub Releases and keep it for a paired PC. */
export async function cacheOfficialRelease(): Promise<void> {
  try {
    await invoke('update_cache_release');
  } catch (e) {
    throw msg(e, "Couldn't save the installer.");
  }
}

/** Open a Windows installer this app already checked. Refuses any other file. */
export async function launchInstaller(path: string): Promise<void> {
  try {
    await invoke('update_launch', { path });
  } catch (e) {
    throw msg(e, "The installer didn't open.");
  }
}

/* ---------- experimental local MCP (desktop, off unless turned on) ---------- */

export type { McpLogEntry, McpPatch, McpStatus };

export async function mcpStatus(): Promise<McpStatus | null> {
  if (!onDesktopApp()) return null;
  try {
    return await invoke<McpStatus>('mcp_status');
  } catch {
    return null;
  }
}

export async function mcpSet(patch: McpPatch): Promise<McpStatus | null> {
  if (!onDesktopApp()) return null;
  try {
    return await invoke<McpStatus>('mcp_set', { patch });
  } catch {
    return null;
  }
}

export async function mcpDisable(): Promise<McpStatus | null> {
  if (!onDesktopApp()) return null;
  try {
    return await invoke<McpStatus>('mcp_disable');
  } catch {
    return null;
  }
}

export async function mcpLog(): Promise<McpLogEntry[]> {
  if (!onDesktopApp()) return [];
  try {
    return await invoke<McpLogEntry[]>('mcp_log');
  } catch {
    return [];
  }
}

/* ---------- Hub command inbox (local files under shared fuwa/) ---------- */

export type HubInboxFile = { name: string; body: string };

export async function hubWriteCommand(app: string, name: string, json: string): Promise<boolean> {
  if (!onDesktopApp()) return false;
  try {
    await invoke('hub_write_command', { app, name, json });
    return true;
  } catch {
    return false;
  }
}

export async function hubInboxList(app: string): Promise<HubInboxFile[]> {
  if (!onDesktopApp()) return [];
  try {
    const list = await invoke<HubInboxFile[]>('hub_inbox_list', { app });
    return Array.isArray(list) ? list : [];
  } catch {
    return [];
  }
}

export async function hubInboxDelete(app: string, name: string): Promise<void> {
  if (!onDesktopApp()) return;
  try {
    await invoke('hub_inbox_delete', { app, name });
  } catch {
    /* gone */
  }
}

export async function hubInboxReject(app: string, name: string, body: string, err: string): Promise<void> {
  if (!onDesktopApp()) return;
  try {
    await invoke('hub_inbox_reject', { app, name, body, err });
  } catch {
    /* best effort */
  }
}

export async function hubReadToday(app: string): Promise<string | null> {
  if (!onDesktopApp()) return null;
  try {
    const text = await invoke<string | null>('hub_read_today', { app });
    return typeof text === 'string' ? text : null;
  } catch {
    return null;
  }
}

export async function hubWriteToday(app: string, json: string): Promise<boolean> {
  if (!onDesktopApp()) return false;
  try {
    await invoke('hub_write_today', { app, json });
    return true;
  } catch {
    return false;
  }
}

export async function hubCommandsEnabled(): Promise<boolean> {
  if (!onDesktopApp()) return false;
  try {
    return (await invoke<boolean>('hub_commands_enabled')) === true;
  } catch {
    return false;
  }
}

export async function hubSetCommandsEnabled(on: boolean): Promise<'ok' | 'missing'> {
  if (!onDesktopApp()) return 'missing';
  try {
    await invoke('hub_set_commands_enabled', { on });
    return 'ok';
  } catch {
    return 'missing';
  }
}

export async function hubSeenIds(): Promise<string[]> {
  if (!inApp()) return [];
  try {
    const list = await invoke<string[]>('hub_seen_ids');
    return Array.isArray(list) ? list.filter((x) => typeof x === 'string') : [];
  } catch {
    return [];
  }
}

export async function hubSeenAdd(id: string): Promise<void> {
  if (!inApp() || !id) return;
  try {
    await invoke('hub_seen_add', { id });
  } catch {
    /* best effort */
  }
}
