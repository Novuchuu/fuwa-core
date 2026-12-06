import { describe, expect, it } from 'vitest';
import { newerVersion, newestElsewhere, olderElsewhere, phoneUpdate } from '../src/versions';
import type { SyncPeer } from '../src/native';

const peer = (name: string, version: string, more: Partial<SyncPeer> = {}): SyncPeer => ({ id: name, name, last: 0, version, format: 1, apk: false, ...more });
const me = { version: '0.2.0', format: 1 };

describe('versions', () => {
  it('compares dotted numbers, not text', () => {
    expect(newerVersion('0.10.0', '0.9.3')).toBe(true);
    expect(newerVersion('0.2.0', '0.2.0')).toBe(false);
    expect(newerVersion('1.0', '0.99.9')).toBe(true);
  });

  it('finds the newest version on any paired device, or heard of through one', () => {
    const n = newestElsewhere([peer('Pixel', '0.3.0'), peer('Laptop', '0.2.0', { best_v: '0.4.0', best_by: 'Desk PC' })], me);
    expect(n).toMatchObject({ version: '0.4.0', by: 'Desk PC', from: null, must: false });
  });

  it('names the PC that can send it, and says when this device must update to sync', () => {
    const pc = peer('Desk PC', '0.3.0', { apk: true, format: 2 });
    expect(newestElsewhere([pc], me)).toMatchObject({ version: '0.3.0', from: pc, must: true });
  });

  it('says nothing when every device is the same or older, or before this one knows its version', () => {
    expect(newestElsewhere([peer('Pixel', '0.2.0'), peer('Old', '0.1.0')], me)).toBeNull();
    expect(newestElsewhere([peer('Pixel', '0.3.0')], { version: '', format: 1 })).toBeNull();
  });

  it('names a paired phone that is ahead, and prefers one that saved the installer', () => {
    const plain = peer('Pixel', '0.4.0', { kind: 'phone' });
    const ready = peer('Tablet', '0.4.0', { kind: 'phone', setup: true });
    const desk = peer('Desk', '0.9.0', { kind: 'pc', setup: true });
    expect(phoneUpdate([plain, desk], me)?.name).toBe('Pixel');
    expect(phoneUpdate([plain, ready], me)?.name).toBe('Tablet');
    expect(phoneUpdate([desk], me)).toBeNull();
  });

  it('picks the oldest device that is behind', () => {
    expect(olderElsewhere([peer('A', '0.1.5'), peer('B', '0.1.0'), peer('C', '0.3.0'), peer('New', '')], me)?.name).toBe('B');
    expect(olderElsewhere([peer('C', '0.3.0')], me)).toBeNull();
  });
});
