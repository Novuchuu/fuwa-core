import { describe, expect, it } from 'vitest';
import { newerVersion, newestElsewhere, olderElsewhere, phoneUpdate, sameAppPeer, versionState } from '../src/versions';
import type { SyncPeer } from '../src/native';

const peer = (name: string, version: string, more: Partial<SyncPeer> = {}): SyncPeer => ({ id: name, name, last: 0, version, format: 1, apk: false, ...more });
const me = { version: '0.2.0', format: 1, app_id: 'fuwa-plan' };

describe('versions', () => {
  it('compares dotted numbers, not text', () => {
    expect(newerVersion('0.10.0', '0.9.3')).toBe(true);
    expect(newerVersion('0.2.0', '0.2.0')).toBe(false);
    expect(newerVersion('1.0', '0.99.9')).toBe(true);
  });

  it('ignores cross-app version gossip and missing app ids', () => {
    const focus = peer('PC', '0.7.1', { app_id: 'fuwa-focus' });
    expect(sameAppPeer(focus, me)).toBe(false);
    expect(newestElsewhere([focus], me)).toBeNull();
    expect(phoneUpdate([focus], me)).toBeNull();
    expect(olderElsewhere([focus], me)).toBeNull();
    expect(versionState(focus, me)).toBe('');
    const legacy = peer('PC', '0.7.1');
    expect(sameAppPeer(legacy, me)).toBe(false);
    expect(newestElsewhere([legacy], me)).toBeNull();
  });

  it('compares only when both sides share the same app slug', () => {
    const planPc = peer('Desk', '0.3.0', { app_id: 'fuwa-plan', apk: true });
    expect(newestElsewhere([planPc], me)).toMatchObject({ version: '0.3.0' });
    expect(
      newestElsewhere([peer('Desk', '0.9.0', { app_id: 'fuwa-focus' }), planPc], me)?.version
    ).toBe('0.3.0');
  });

  it('finds the newest version on any paired device, or heard of through one', () => {
    const n = newestElsewhere(
      [peer('Pixel', '0.3.0', { app_id: 'fuwa-plan' }), peer('Laptop', '0.2.0', { app_id: 'fuwa-plan', best_v: '0.4.0', best_by: 'Desk PC' })],
      me
    );
    expect(n).toMatchObject({ version: '0.4.0', by: 'Desk PC', from: null, must: false });
  });

  it('names the PC that can send it, and says when this device must update to sync', () => {
    const pc = peer('Desk PC', '0.3.0', { apk: true, format: 2, app_id: 'fuwa-plan' });
    expect(newestElsewhere([pc], me)).toMatchObject({ version: '0.3.0', from: pc, must: true });
  });

  it('says nothing when every device is the same or older, or before this one knows its version', () => {
    expect(newestElsewhere([peer('Pixel', '0.2.0', { app_id: 'fuwa-plan' }), peer('Old', '0.1.0', { app_id: 'fuwa-plan' })], me)).toBeNull();
    expect(newestElsewhere([peer('Pixel', '0.3.0', { app_id: 'fuwa-plan' })], { version: '', format: 1, app_id: 'fuwa-plan' })).toBeNull();
  });

  it('names a paired phone that is ahead, and prefers one that saved the installer', () => {
    const plain = peer('Pixel', '0.4.0', { kind: 'phone', app_id: 'fuwa-plan' });
    const ready = peer('Tablet', '0.4.0', { kind: 'phone', setup: true, app_id: 'fuwa-plan' });
    const desk = peer('Desk', '0.9.0', { kind: 'pc', setup: true, app_id: 'fuwa-plan' });
    expect(phoneUpdate([plain, desk], me)?.name).toBe('Pixel');
    expect(phoneUpdate([plain, ready], me)?.name).toBe('Tablet');
    expect(phoneUpdate([desk], me)).toBeNull();
  });

  it('picks the oldest device that is behind', () => {
    expect(
      olderElsewhere(
        [peer('A', '0.1.5', { app_id: 'fuwa-plan' }), peer('B', '0.1.0', { app_id: 'fuwa-plan' }), peer('C', '0.3.0', { app_id: 'fuwa-plan' }), peer('New', '')],
        me
      )?.name
    ).toBe('B');
    expect(olderElsewhere([peer('C', '0.3.0', { app_id: 'fuwa-plan' })], me)).toBeNull();
  });

  it('uses the freshest peer row when several share a name', () => {
    const stale = peer('36020962', '0.1.0', { app_id: 'fuwa-plan', last: 1 });
    const fresh = peer('Pixel', '0.4.1', { app_id: 'fuwa-plan', last: 9, kind: 'phone' });
    expect(phoneUpdate([stale, fresh], me)?.version).toBe('0.4.1');
    expect(olderElsewhere([fresh], { version: '0.5.0', format: 1, app_id: 'fuwa-plan' })?.version).toBe('0.4.1');
  });
});