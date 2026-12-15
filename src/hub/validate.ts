import type { HubApp, HubCommand, HubEntity, HubOp } from './types';

const APPS: HubApp[] = ['focus', 'plan', 'note', 'cards'];
const OPS: HubOp[] = ['add', 'edit', 'remove', 'restore', 'check'];
const ENTITIES: HubEntity[] = ['task', 'habit', 'checkin', 'event', 'due', 'line', 'deck', 'card'];

export function parseHubCommand(raw: unknown): HubCommand | null {
  if (!raw || typeof raw !== 'object') return null;
  const o = raw as Record<string, unknown>;
  if (o.v !== 1) return null;
  if (typeof o.id !== 'string' || !o.id || o.id.length > 80) return null;
  if (typeof o.ts !== 'number' || !Number.isFinite(o.ts)) return null;
  if (typeof o.from !== 'string' || !o.from) return null;
  if (typeof o.app !== 'string' || !APPS.includes(o.app as HubApp)) return null;
  if (typeof o.op !== 'string' || !OPS.includes(o.op as HubOp)) return null;
  if (typeof o.entity !== 'string' || !ENTITIES.includes(o.entity as HubEntity)) return null;
  const eid = o.eid === undefined ? undefined : String(o.eid);
  if (o.op === 'add' && (!eid || !eid.trim())) return null;
  if (o.op !== 'add' && (!eid || !eid.trim())) return null;
  const fields = o.fields && typeof o.fields === 'object' && !Array.isArray(o.fields) ? (o.fields as Record<string, unknown>) : {};
  let base: HubCommand['base'];
  if (o.base && typeof o.base === 'object' && !Array.isArray(o.base)) {
    const b = o.base as Record<string, unknown>;
    base = {};
    if (b.mod !== undefined) {
      const mod = Number(b.mod);
      if (Number.isFinite(mod)) base.mod = mod;
    }
  }
  return {
    v: 1,
    id: o.id,
    ts: o.ts,
    from: o.from,
    app: o.app as HubApp,
    op: o.op as HubOp,
    entity: o.entity as HubEntity,
    eid,
    fields,
    base,
  };
}

export function newCommandId(): string {
  const hex = crypto.getRandomValues(new Uint8Array(8));
  let s = '';
  for (const b of hex) s += b.toString(16).padStart(2, '0');
  return `c-${s}`;
}

export function newEntityId(prefix = 'i-hub'): string {
  const hex = crypto.getRandomValues(new Uint8Array(6));
  let s = '';
  for (const b of hex) s += b.toString(16).padStart(2, '0');
  return `${prefix}-${s}`;
}