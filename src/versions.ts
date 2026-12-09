/*
 * Comparing app versions between paired devices. Every sync passes along the newest version each device has
 * heard of (`best_v`), so news of an update reaches all your devices, even ones that never meet the newest.
 * The update banner (ui/UpdateBanner.svelte) and the Sync page both read these.
 */
import type { SyncPeer } from './native';

/** "0.10.2" > "0.9.0". Compares the dotted numbers; anything else counts as 0. */
export function newerVersion(a: string, b: string): boolean {
  const pa = a.split(/[.-]/).map((x) => parseInt(x, 10) || 0);
  const pb = b.split(/[.-]/).map((x) => parseInt(x, 10) || 0);
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    if ((pa[i] ?? 0) !== (pb[i] ?? 0)) return (pa[i] ?? 0) > (pb[i] ?? 0);
  }
  return false;
}

export type SyncMe = { version: string; format: number; app_id?: string };

/** Only compare versions when both sides run the same Fuwa app (same slug). Missing app id: no notice. */
export function sameAppPeer(p: SyncPeer, me: SyncMe): boolean {
  const a = me.app_id?.trim();
  const b = p.app_id?.trim();
  return !!(a && b && a === b);
}

/**
 * How another device's version stands against this one's. 'update-me': it has a newer data format, so this
 * device must update to sync. 'update-them': it has an older format and must update. 'newer': same format, a
 * newer app it can hand over. '' when nothing needs saying.
 */
export function versionState(p: SyncPeer, me: SyncMe): 'update-me' | 'update-them' | 'newer' | '' {
  if (!sameAppPeer(p, me)) return '';
  if (!p.format || !p.version) return '';
  if (p.format > me.format) return 'update-me';
  if (p.format < me.format) return 'update-them';
  if (p.apk && me.version && newerVersion(p.version, me.version)) return 'newer';
  return '';
}

export interface Newest {
  version: string;
  /** The device that has it (or that a paired device heard has it). */
  by: string;
  /** A paired PC that can send this phone that version right now, or null. */
  from: SyncPeer | null;
  /** This device can't sync with a paired one until it updates. */
  must: boolean;
}

/** The newest version of this app on any paired device (or heard of through one), when it's newer than this one. */
export function newestElsewhere(peers: SyncPeer[], me: SyncMe): Newest | null {
  if (!me.version) return null;
  let best: Newest | null = null;
  for (const p of peers) {
    if (!sameAppPeer(p, me)) continue;
    const seen: [string, string][] = [[p.version, p.name]];
    if (p.best_v) seen.push([p.best_v, p.best_by || p.name]);
    for (const [v, by] of seen) {
      if (!v || !newerVersion(v, me.version)) continue;
      if (!best || newerVersion(v, best.version)) best = { version: v, by, from: null, must: false };
    }
  }
  if (!best) return null;
  const b = best;
  b.from = peers.find((p) => sameAppPeer(p, me) && p.apk && p.version === b.version) ?? null;
  b.must = peers.some((p) => versionState(p, me) === 'update-me');
  return b;
}

/**
 * A paired phone (or a device that hasn't said it's a PC) with a newer version of this app.
 * Prefers one that already has the Windows installer saved. Null when nothing paired is ahead.
 */
export function phoneUpdate(peers: SyncPeer[], me: SyncMe): SyncPeer | null {
  if (!me.version) return null;
  const phones = peers.filter((p) => sameAppPeer(p, me) && p.kind !== 'pc' && p.version && newerVersion(p.version, me.version));
  phones.sort((a, b) => (newerVersion(a.version, b.version) ? -1 : 1));
  const newest = phones[0];
  if (!newest) return null;
  return phones.find((p) => p.version === newest.version && p.setup) ?? newest;
}

/** The paired device with the oldest version of this app, when it's older than this one, or null. */
export function olderElsewhere(peers: SyncPeer[], me: SyncMe): SyncPeer | null {
  if (!me.version) return null;
  return (
    peers
      .filter((p) => sameAppPeer(p, me) && p.version && newerVersion(me.version, p.version))
      .sort((a, b) => (newerVersion(a.version, b.version) ? 1 : -1))[0] ?? null
  );
}